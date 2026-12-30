//! [`Snapshot`] — the serialised world state — and the versioned binary
//! container ([`encode`] / [`decode`]) that wraps it with integrity and
//! version metadata.
//!
//! ## Container layout (little-endian)
//!
//! ```text
//! offset  size  field
//! 0       8     magic           b"BYRSAVE\0"
//! 8       2     version_major   reject on mismatch
//! 10      2     version_minor   advisory; newer minor still loads
//! 12      8     schema_fpr      registry fingerprint (type-set drift)
//! 20      4     crc32           over the payload bytes only
//! 24      8     payload_len     length of the JSON payload
//! 32      …     payload         serde_json of `Snapshot`
//! ```
//!
//! The payload is JSON (the "simple serde format" v1 mandates); the
//! framing is binary so corruption, truncation, and version skew are
//! detected before any deserialisation is attempted.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::SaveError;

/// Container magic bytes.
pub const FORMAT_MAGIC: &[u8; 8] = b"BYRSAVE\0";
/// Incompatible-format version. Bumped only when old saves can't be read.
///
/// # SAVE-D2-01 invariant — intra-type shape changes need a MAJOR bump
///
/// [`SaveRegistry::schema_fingerprint`](crate::SaveRegistry::schema_fingerprint)
/// is deliberately coarse: it hashes the ordered set of column *type keys*,
/// not field layout, so it catches add/remove/rename of a *type* but **not**
/// a field change *within* a saved type. The intended backstop for intra-type
/// change is `serde_json::from_value` failing at load — but that only fires
/// when the new field is *required*. A field added with `#[serde(default)]`,
/// or as `Option<T>` (serde silently defaults a missing `Option` to `None`),
/// loads an OLD save **silently default-filled** instead of rejecting it.
///
/// Until a versioned migrator chain exists, the only safe way to change the
/// serialised shape of any save-participating struct — including types
/// *nested* inside a saved column (e.g. an `Inventory` item, an
/// `AnimationStack` layer) — is to bump `FORMAT_MAJOR` here, which `decode`
/// rejects across. A `serde_default_on_saved_struct_requires_format_major_bump`
/// guard test (in the binary's `save_io`, beside `build_save_registry`) trips
/// on the `#[serde(default)]` half of this footgun; the new-`Option` half
/// rides this doc rule (legitimate `Option`s — e.g. `AnimationStack::root_entity`
/// — already exist, so it can't be caught statically). See #1714.
/// Version 2 invalidates version-1 snapshots that serialized Skyrim Health
/// under engine-enum key `24`. ActorValues now use the authored/remapped
/// `AVHealth` FormID in the same key space as CTDA `GetActorValue`.
/// Version 3 makes quest lifecycle fields required. Version 2 briefly added
/// them with `serde(default)`, which allowed older snapshots to load with
/// silently invented state (#3020).
/// Version 4 adds required `reach`/`speed` fields to `EquippedWeapon`
/// (#3096). Pre-v4 saves have no on-disk value for either — rejecting them
/// outright is correct here (per this doc's rule) rather than defaulting
/// to `0.0`, which is indistinguishable from an authored "undecoded" weapon.
/// Version 5 adds required `Material.water_shader_flags`,
/// `Material.is_water_shader`, `RigidBodyData.collidable`, and the saved
/// `CharacterController` column (#3164/#3165).
/// Version 6 adds required `Material.texture_clamp_mode`,
/// `Material.src_blend_mode`, `Material.dst_blend_mode` — the NIFAL
/// canonical-boundary fields added by #2571 (OBL-D5-01).
/// Version 7 adds required canonical glass-optics and Bethesda authored
/// lighting-response fields to saved `Material` / material-texture state.
/// Older snapshots cannot reconstruct those source values safely.
/// Version 8 moves `EquipmentSlots`' wielded weapon out of biped occupancy
/// bit 31 into a required `weapon` field (#3112). Bit 31 is a real
/// authorable Skyrim+ `BOD2` slot (body-part 61 / `FX01`), so pre-v8 saves
/// cannot distinguish "an armor occupies slot 61" from "this is the wielded
/// weapon" — the ambiguity the field split exists to remove. Defaulting the
/// new field would re-introduce exactly that guess, so old snapshots are
/// rejected instead.
/// Version 9 adds a required `Seated.animation_restore` — the actor's
/// `AnimationPlayer` playback state as it stood *before* `sandbox_seat_system`
/// parked it on the sit-enter clip's final frame (#3333). Both `Seated` and
/// `AnimationPlayer` are saved columns, so a pre-v9 snapshot of a seated actor
/// persists the *parked* player (`playing = false`, pinned on the last frame)
/// with no record of what preceded it. Un-seating such an actor after load —
/// which `ambient_ai_package_system` does on any schedule handover — would
/// have nothing to restore, and the actor walks its next package frozen in a
/// chair pose for the rest of the session. Defaulting the new field would be a
/// guess at the actor's idle clip and phase, the exact footgun this doc's
/// `Option` / `serde(default)` rule exists to prevent, so old snapshots are
/// rejected instead.
/// Version 10 adds a required `Material.parallax_height_in_alpha` — the
/// NIFAL canonical-boundary flag recording that a material's height map
/// carries its values in the texture's alpha channel rather than `.r` (#3530,
/// Oblivion's `APPLY_HILIGHT2` parallax route). Same class as the v5/v6/v7
/// `Material` additions.
///
/// Unlike v8 and v9, `false` would in fact have been the correct value for
/// every pre-v10 snapshot: no build before this one could detect Oblivion
/// parallax, so no saved material was ever in the alpha-height state. The
/// bump is taken anyway because this doc's rule and its
/// `serde_default_on_saved_struct_requires_format_major_bump` guard are
/// deliberately blanket — a per-field "but this default is safe" judgement is
/// the exact reasoning #1714 (SAVE-D2-01) removed from the loop, and the
/// judgement is only safe while the field's meaning never changes. Recorded
/// here so a future migrator chain can reclassify this one as compatible
/// rather than re-derive whether it was.
/// Version 11 changes saved `PapyrusProviderContinuationQueue` calls from a
/// flat vector of already-resolved values to typed literal/local argument
/// expressions. The old flat JSON shape does not deserialize into the tagged
/// argument enum, and no migrator exists yet, so pre-v11 saves are rejected.
/// Version 12 adds the stable legacy-script principal to every suspended
/// provider continuation. Resuming without it would collapse principal-private
/// compatibility storage into an unauthenticated global namespace.
/// Version 13 extends the same ownership requirement to provider barriers
/// embedded in saved quest/scene fragment continuations.
/// Version 14 adds principal-owned, in-progress ModEvent builder handles to
/// extension state so a suspended Papyrus handler can resume them safely.
/// Version 15 adds fixed SendModEvent statements with a resolved portable
/// sender to saved provider tails. Pre-v15 continuations cannot represent that
/// tagged instruction and are rejected rather than resumed anonymously.
/// Version 16 adds explicit JContainers retain counts and recovery tags to the
/// principal-private container registry. Older saves cannot reconstruct those
/// ownership relationships without risking premature collection or leaks.
/// Version 17 adds typed scalar provider expressions to saved continuation
/// tails. Older saves cannot represent the expression node without silently
/// changing a resumed handler's result.
/// Version 18 adds computed provider receiver arguments and their proven
/// object types to saved continuation tails. Older saves cannot reconstruct
/// the receiver expression or its dispatch type without changing a resumed
/// handler's result, so they are rejected rather than default-filled.
/// Version 19 (#3073, NIFAL-D1) adds `Material::parallax_height_scale` /
/// `parallax_max_passes` as required fields on the registered `Material`
/// column, resolved once at the parser→`Material` boundary instead of
/// re-derived `.unwrap_or(0.04)`/`.unwrap_or(4.0)` at each spawn site. Like
/// v10's `parallax_height_in_alpha`, the shared defaults happen to be the
/// correct value for every pre-v19 snapshot — the bump is taken anyway per
/// the same blanket rule that field's doc explains.
/// Version 20 (#3701, ECS-2026-08-30-D10-01) adds `AnimationLayer::
/// blend_in_target` — the weight a blending-in layer ramps toward — as a
/// required field on the registered `AnimationStack` column's nested layer
/// type (this doc's own "an AnimationStack layer" example, above). Fixes a
/// latent bug where `with_blend_in` zeroed `weight` itself and
/// `effective_weight()` multiplied that zero by the ramp progress, so a
/// blending-in layer contributed nothing until snapping to full weight on
/// completion; `weight` is now the live per-tick value and
/// `blend_in_target` is what it ramps toward. No pre-v20 snapshot has a
/// correct value to infer here — the field didn't exist for `weight` to be
/// derived from — so old snapshots are rejected rather than guessed at.
/// Version 21 (#2573, OBL-D5-03) adds `Material::specular_authored` as a
/// required field on the registered `Material` column — whether
/// `specular_color` was actually authored by a bound `NiMaterialProperty` /
/// `BSLightingShaderProperty`, as opposed to still holding the unauthored
/// struct default. Like v10's `parallax_height_in_alpha` and v19's
/// `parallax_height_scale`/`parallax_max_passes`, `false` happens to be the
/// correct value for every pre-v21 snapshot (every prior build's
/// `resolve_pbr` treated the field as unconditionally absent), but the
/// bump is taken anyway per this doc's blanket rule.
/// Version 22 (#3159, SCR-D5-2026-08-20-01) adds two variants to the
/// `Effect` enum — `SetLocked` and `SetLockLevel` — which reaches a
/// snapshot through the registered `FragmentExecutionQueue` resource
/// (suspended `Utility.Wait` / `WaitForActors3DLoaded` fragment
/// continuations hold a `Vec<Effect>` tail). The bump was taken under the
/// blanket rule, like every field addition above.
///
/// #4140 — this doc previously justified v22 as *required* rather than
/// blanket, on the grounds that "serde's index-based representation means
/// the new variants shift the discriminant of every later one". That is
/// wrong for the format this subsystem actually writes, and it matters
/// because this doc is the citable precedent for future bump calls.
///
/// The payload is `serde_json` (see [`Snapshot`]'s encode path), and
/// `Effect` carries a plain `#[derive(Serialize, Deserialize)]` with no
/// `tag`/`repr` attribute — so it uses serde's default *externally
/// tagged* representation: `{"SetLocked": {…}}`, keyed by the variant
/// **name**, never by ordinal. `serde_json`'s serializer ignores the
/// `variant_index` that `serde_derive` passes it; only non-self-describing
/// binary formats consult it, and saves do not use one. Inserting a
/// variant at any position is therefore backward-compatible for decoding
/// a pre-v22 tail, exactly as #3489 concluded for `Effect::Enable` on
/// this same enum three bumps earlier — correctly, and without a bump.
///
/// The bump fails closed (a clean `UnsupportedVersion` rejection, never
/// silent misdecode), so it is not worth reverting now that it has
/// shipped; the cost was invalidating pre-#3159 saves unnecessarily. The
/// rule to carry forward: for externally-tagged JSON, *adding* a variant
/// is compatible, while changing an **existing** variant's field shape is
/// not — that distinction is what the "discriminant shift" framing
/// obscured.
///
/// v22 -> v23: `CinematicPresentationState` gained six new fields (MQ101
/// chargen-gate state driven by the new `Effect::SetInChargen`/
/// `ShowRaceMenu`/`RequestSave` primitives: `in_chargen`/
/// `chargen_wait_for_race_sex`/`chargen_stay_in_first_person`/
/// `race_menu_shown_count`/`save_requested_count`/`last_save_was_auto`).
/// #4322 later renamed the first three to Skyrim's declared parameter names
/// (`disable_saving`/`disable_waiting`/`show_controls_disabled_message`) with
/// `serde(alias)` for the old keys, so v23 saves still decode — no bump.
/// SAVE-D2-01 (#1714) forbids `#[serde(default)]` as the compatibility
/// mechanism here — it would mask a real intra-type change — so a pre-v23
/// save (missing those keys entirely) is rejected by the version check
/// rather than silently misdecoded or defaulted.
///
/// v23 -> v24 (#4422): `Material` gained the required field
/// `detail_neutral` — the encoded-space detail-combine neutral declared at
/// the NIFAL boundary (FaceTint 65/255 vs the classic MODULATE2X 128/255).
/// Same shape of change as v19/v21 on this same column: the pre-v24 value
/// would always be the MODULATE2X default, but the blanket rule takes the
/// bump rather than `#[serde(default)]`-masking it, so a pre-v24 save is
/// rejected by the version check instead of decoded with a field its
/// writer never produced.
///
/// v24 -> v25 (#4465): `ReferenceState` gained the required `picked_up`
/// tombstone field (P3 pickups — the durable half of the `PickedUp`
/// marker, carried through the registered `PersistentReferenceStates`
/// resource). The P3 commit had landed it with `#[serde(default)]`, the
/// exact masked intra-type change SAVE-D2-01 (#1714) exists to prevent;
/// per the blanket rule the default is removed and a pre-v25 save is
/// rejected by the version check rather than silently default-filled.
///
/// v25 -> v26 (#4282/#4334): `Material` gained the optional capture-only
/// `wetness`/`luminance` envelope fields (the NIFAL sink for
/// `BSSPWetnessParams`/`BSSPLuminanceParams`), changing the registered
/// `Material` column's serialized shape the same way v19/v21/v24's field
/// additions did — optional or not, the blanket rule takes the bump.
/// `ReferenceScriptState` joins the saved registry the same frame (the
/// once-only-script ledger, #4334): a newly saved resource, not a shape
/// change to an existing column; pre-v26 snapshots are rejected by the
/// version check so a re-armed trigger cannot survive a load.
///
/// v26 -> v27 (#4415): `SpellList` joins the saved registry — the actor's
/// spells, which `AddSpell`/`RemoveSpell` now mutate and whose permanent
/// value changes the already-saved `ActorValues` column carries. A new
/// column, not a shape change to an existing one; pre-v27 snapshots are
/// rejected by the version check, like v26's `ReferenceScriptState`.
///
/// v27 -> v28 (#4414): `FactionRelations` joins the saved registry — the
/// directed, `FormRef`-keyed faction reactions `Faction.SetEnemy` sets, now
/// read by ambient faction hostility. A new resource column; pre-v28
/// snapshots are rejected by the version check, like v27's `SpellList`.
///
/// v28 -> v29 (#4813): `ReferenceEnableState` gained the required `enabled`
/// set — a scripted `Enable()` is now recorded, not just a cleared disable,
/// so it can override a placement's authored "Initially Disabled" flag
/// across cell loads. A shape change to an existing resource column; the
/// field carries no `serde(default)` (#4465), so pre-v29 saves are rejected.
///
/// v29 -> v30 (#4819): `ReferenceState` (inside `PersistentReferenceStates`)
/// gained the required `spells` field, so a parked actor's `SpellList`
/// survives eviction beside the `ActorValues` its constant spells modify.
/// No `serde(default)`; pre-v30 saves are rejected.
///
/// v30 -> v31 (#5042): every `ActorValue` (inside `ActorValues`, and so
/// inside `ReferenceState`) gained the required `base_authored` flag. A
/// modifier-only entry's `0.0` base is a placeholder that the ruleset
/// replaces with the derived formula; an authored base is data. Pre-v31
/// saves cannot tell the two apart, and defaulting either way would
/// re-create the bug for one of the two populations, so they are rejected.
///
/// v31 -> v32 (#5017): `ActorControlState` gained the required `unconscious`
/// flag, and the parked `ReferenceState` gained the required `control`
/// field that carries it across eviction. No `serde(default)`; pre-v32 saves
/// are rejected.
///
/// v32 -> v33 (#5367 Phase L, `14cff35ae`): a new saved resource,
/// `DialogueSpokenInfoForms` — the spoken Say-Once ledger that
/// disqualifies already-said lines in dialogue selection. A pre-v33 save
/// carries no ledger, so every said-once line would re-qualify after a
/// load; rejected like the other resource-column additions. (The element
/// later widened from a bare INFO FormID to a `(speaker, INFO)` pair at
/// #5300's v38 bump.)
///
/// v33 -> v34 (#5412): every `ActorValue` gained the required `set_override`
/// layer — the destination for a deliberate `SetBase` on the player's
/// derived pools, split out of the constant-spell `permanent_mod` so an
/// ability's add/remove stays lossless on both sides. No `serde(default)`
/// (#1714); pre-v34 saves are rejected.
///
/// v34 -> v35 (#5394): a new resource column, `StoryEventAliasFill` — each
/// Story-Manager-started quest's event slots, persisted as reference FormIds
/// so a restored quest's `FromEvent` aliases re-fill after a load. A pre-v35
/// save carries no record of those events, so its restored SM quests would
/// silently keep unbound aliases; rejected like the other column additions.
///
/// v35 -> v36 (Wave 4, dependency-followups plan): `RigidBodyData` gained
/// the required `surface_material` byte — the body-level reduction of the
/// collision authoring's Havok material, carried through the NIF import
/// for the surface-aware footstep consumer (`surface_material_under`).
/// A registered column with no `serde(default)`: a pre-v36 save has no
/// key to read and is rejected, per the blanket rule.
///
/// v36 -> v37 (#5542): that same column widened `u8` -> `u32` — Skyrim's
/// `SkyrimHavokMaterial` is the CRC32 of the Creation Kit material name,
/// which a byte truncated into 8 colliding pairs and made unjoinable to
/// MATT records. The serialized representation changes shape (a u32 where
/// a u8 was), so a v36 save cannot be re-read as v37 and is rejected,
/// same rule as any column-shape change.
///
/// v37 -> v38 (#5300): `DialogueSpokenInfoForms` — the spoken Say-Once
/// ledger — changed its element from a bare INFO FormID (`u32`) to a
/// `(speaker reference FormID, INFO FormID)` pair, because Say Once is
/// per actor (CK Topic Info: "can only be said once by any given Actor …
/// a different actor that qualifies may say it"). The set's element shape
/// changed, so a v37 save cannot be re-read and is rejected.
///
/// v38 -> v39 (M47.2): the fragment `Effect::AddItem` container widened from
/// an `ObjectRef` to an `ActorRef` (so `Game.GetPlayer().AddItem(..)` lowers),
/// and `Effect::RemoveItem` joined the enum. Pending fragment tails
/// (`FragmentExecutionQueue`) serialize `Effect`s, so a v38 save carrying a
/// queued `AddItem` cannot be re-read as v39 and is rejected.
///
/// v39 -> v40 (M47.2): a new resource column, `QuestScriptVariables` — the
/// quest-script property writes `GetVMQuestVariable` conditions read. A
/// pre-v40 save carries none of them, so a restored quest would re-gate its
/// dialogue on authored defaults; rejected like the other column additions.
///
/// v40 -> v41 (M47.2): `Effect::Conditional`'s guards widened from the
/// `StageDoneGuard` struct to the `FragmentGuard` enum (running / stage /
/// objective / global / quest-variable reads). Queued fragment tails carry
/// `Effect`s, so a v40 save with a queued conditional cannot be re-read.
///
/// v41 -> v42 (M47.2): a new resource column, `ScriptedFactionChanges` (the
/// scripted faction-membership ledger), and `Effect::ChangeFaction`. A pre-v42
/// save has no ledger, so scripted memberships would silently revert;
/// rejected like the other column additions.
///
/// v42 -> v43 (M47.2): a new resource column, `LocationAliasBindings` (the
/// locations quest location aliases hold). A pre-v43 save has none, so a
/// restored quest's randomly picked locations would re-roll; rejected like
/// the other column additions.
///
/// v43 -> v44 (M47.2): `Effect::AddItem` / `Effect::RemoveItem`'s `count`
/// widened from a `u32` to `ItemCount` (a literal or a global read when the
/// effect applies). Queued fragment tails carry `Effect`s, so a v43 save
/// with a queued item transfer cannot be re-read and is rejected. The parked
/// reference state also gained the actor's `Perks` (scripted `AddPerk` /
/// `RemovePerk` survive eviction).
///
/// v44 -> v45 (M47.2): a new resource column, `CreatedReferences` (quests'
/// Created Object "At" references). A pre-v45 save has none, so a running
/// quest's created actors would be lost; rejected like the other column
/// additions.
///
/// v45 -> v46 (M47.2): a new component column, `CharacterLevel` — level and
/// XP toward the next, now accumulated by Fallout kill experience (#2947's
/// re-derived exemption ended). A pre-v46 save carries none.
///
/// v46 -> v47 (M47.2): a new resource column, `AliasOverrides` (scripted
/// `ForceRefTo` / `Clear`). A pre-v47 save has none, so a forced alias would
/// fall back to its authored fill; rejected like the other column additions.
///
/// v47 -> v48 (M47.2): a new resource column, `ReferenceActivationBlocks`
/// (script `BlockActivation`). A pre-v48 save has none, so a blocked door
/// would open again; rejected like the other column additions.
///
/// v48 -> v49 (M47.2): a new resource column, `MapMarkers` (script
/// `AddToMap`). A pre-v49 save has none, so discovered markers would hide
/// again; rejected like the other column additions.
///
/// v49 -> v50 (M47.2): a new resource column, `LocationClearState` (cleared
/// locations and dead bosses). A pre-v50 save has none, so cleared dungeons
/// would read as uncleared; rejected like the other column additions.
///
/// v50 -> v51 (M47.2): a new component column, `Bleedout` (essential actors
/// down at zero health). A pre-v51 save has none, so an actor saved
/// mid-bleedout would stand at zero health; rejected like the other column
/// additions.
///
/// v51 -> v52 (M47.2): a new resource column, `ActorBaseProtectionOverrides`
/// (script `ActorBase.SetEssential` / `SetProtected`). A pre-v52 save has
/// none, so a scripted essential flag would revert to the authored one;
/// rejected like the other column additions.
///
/// v52 -> v53 (M47.2): a new component column, `LevelUpPoints` (unspent
/// level-up skill points and perks). A pre-v53 save has none, so banked
/// points would be lost; rejected like the other column additions.
///
/// v53 -> v54 (M47.2): a new resource column, `ScriptedRelationships`
/// (script `SetRelationshipRank`). A pre-v54 save has none, so changed
/// relationships would revert; rejected like the other column additions.
///
/// v54 -> v55 (M47.2): `Effect::EvaluatePackage`'s actor became an
/// `ActorRef` (so a dialogue line's speaker re-evaluates), changing the
/// shape of saved fragment continuations.
///
/// v55 -> v56 (M47.2): a new resource column, `ScriptedKeywords` (script
/// `AddKeyword` / `RemoveKeyword`). A pre-v56 save has none, so changed
/// keywords would revert; rejected like the other column additions.
///
/// v56 -> v57 (M47.2): `ActorControlState` gained the required `ghost`
/// flag (`Actor.SetGhost`); a pre-v57 save has none.
///
/// v57 -> v58 (M47.2): `Effect::QuestScope` gained the required `bindings`
/// (an inlined function's arguments), changing saved fragment continuations.
///
/// v58 -> v59 (M47.2): `Effect::SetActorValue` / `SetActorValueNamed`
/// carry a run-time `ValueExpr` instead of a literal.
///
/// v59 -> v60 (M47.2): `Effect::SetGlobalValue` carries a `ValueExpr`, and
/// `Effect::SetGlobalRelative` folded into it.
///
/// v60 -> v61 (M47.2): `CreatedReference` gained the required `deletion`
/// (`DeleteWhenAble`).
///
/// v61 -> v62 (M47.2): a new resource column, `QuestScriptObjects` (the
/// Papyrus VM's object-valued quest script variables).
///
/// v62 -> v63 (M47.2): `Effect::Interpret` gained the required `resume`
/// (a Papyrus VM run suspended by `Utility.Wait`, every frame of its call
/// chain).
///
/// v63 -> v64 (M47.2): `ScriptObject` gained `Str` (string script variables
/// and script states), `VmFrame` its `owner` / `defined_in` / `state`, and
/// `Effect::Interpret` its event `args`.
///
/// v64 -> v65 (M47.2): a new resource column, `ScriptUpdates` (Papyrus
/// `RegisterForUpdate` / `RegisterForSingleUpdate` and GameTime
/// registrations, with the clocks they count).
///
/// v65 -> v66 (M47.2): `Effect::IncrementStat`, `ValueExpr::MiscStat`, and a
/// new resource column, `MiscStats` (script-kept misc stats).
///
/// v66 -> v67 (M47.2): `UpdateRegistration` gained the required `timer`
/// (Fallout 4 `StartTimer` / `StartTimerGameTime` IDs).
///
/// v67 -> v68 (M47.2): `PropertyValue` gained `Struct` (FO4 VMAD struct and
/// array-of-struct properties), which a saved continuation's VMAD carries.
///
/// v68 -> v69 (M47.2): `PackageFragmentEvent` / `PackageScriptFragment`, the
/// `PACK` VMAD fragment bindings (serialized types reachable from the save).
///
/// v69 -> v70 (M47.2): `Effect::AddAchievement` and the `Achievements`
/// resource column.
///
/// v70 -> v71 (M47.2): `Effect::SetPlayerTeammate` / `SetDoingFavor`,
/// `FragmentGuard::ActorFollower` and the `FollowerState` resource column.
///
/// v71 -> v72 (M47.2, #5763): `VmResume` gained the required `carried_steps`
/// (the statements a frame-budget yield carries so the per-run cap still
/// bounds the whole run), reachable through a saved continuation.
///
/// v72 -> v73 (M47.2): the `DistanceWatches` resource column (Papyrus
/// `RegisterFor…DistanceEvent` registrations).
///
/// v73 -> v74 (M47.2): `ScriptObject` gained `Int` / `Float` / `Bool` /
/// `Array` / `Struct` — arrays and structs held in script variables.
///
/// v74 -> v75 (M47.2): the `AliasCollections` resource column (script-filled
/// `RefCollectionAlias` members).
///
/// v75 -> v76 (M47.2): `FragmentGuard::HasLocRefType`.
///
/// v76 -> v77 (M47.2): the `EventRegistrations` resource column (Papyrus
/// custom / remote events) and `VmStored::Array` (an event's `Var[]`).
///
/// v77 -> v78 (M47.2): `Effect::AdvanceSkill` and the `SkillProgress`
/// resource column (banked skill usage XP).
///
/// v78 -> v79 (M47.2): `Effect::SetLinkedRef` and the `LinkedRefOverrides`
/// resource column (links scripts set).
///
/// v79 -> v80 (M47.2): `FactionChange::RemoveAll` (`RemoveFromAllFactions`).
///
/// v80 -> v81 (M47.2): `CreatedReferences` gained the script-created records
/// and FormID counter (`PlaceAtMe`).
///
/// v81 -> v82 (M47.2): the `AliasScriptOwners` resource column (alias script
/// owner ids and started quests).
///
/// v82 -> v83 (M47.2): the `HitRegistrations` resource column
/// (`RegisterForHitEvent`).
///
/// v83 -> v84 (M47.2): `Effect::Kill.silent` (`KillSilent`) and
/// `Effect::MoveToEditorLocation`.
///
/// v84 -> v85 (M47.2): `FragmentGuard::ActorInCombat` (`IsInCombat`).
///
/// v85 -> v86 (M47.2): the `LocationKeywordData` resource column,
/// `Effect::SetLocationKeywordData` and `ValueExpr::LocationKeywordData`.
///
/// v86 -> v87 (M47.2): the `ReferenceFlags` resource column
/// (`SetNoFavorAllowed`, `SetActorCause`).
///
/// v87 -> v88 (M47.2): the `InputLayers` resource column
/// (`InputEnableLayer`).
///
/// v88 -> v89 (M47.2): `Effect::ForceLocationTo` and
/// `AliasOverride::ForcedLocation`.
///
/// v89 -> v90 (M47.2): `ValueExpr::ActorValueReading` (`GetBaseValue`,
/// `GetValuePercentage`).
///
/// v90 -> v91 (M47.2): `Effect::MoveTo` gained `offset` and `match_rotation`.
///
/// v91 -> v92 (M47.2): `Effect::SetLocRefType` and the `LocRefTypeOverrides`
/// resource column.
///
/// v92 -> v93 (M47.2): `Effect::DamageActorValue` (`DamageValue`,
/// `RestoreValue`).
///
/// v93 -> v94 (M47.2): the `FormListAdditions` resource column
/// (`FormList.AddForm`).
///
/// v94 -> v95 (M47.2): `Effect::StopCombatAlarm`.
///
/// v95 -> v96 (M47.2): `Effect::SetCrimeFaction` and the
/// `CrimeFactionOverrides` resource column.
///
/// v96 -> v97 (M47.3): the `ObScriptQuestLocals` resource column (quest
/// script locals, `GetQuestVariable`).
///
/// v97 -> v98 (M47.2): the `SpeechcraftOutcomes` (`SetBribed` /
/// `SetIntimidated`), `AnimArchetypeOverrides` (`ChangeAnimArchetype`) and
/// `ScannedReferences` (`SetScanned` / `AddToMapScanned`) resource columns.
///
/// v98 -> v99 (M47.2): `ReferenceFlags` gained the `IgnoreFriendlyHits` and
/// `SetCanDoCommand` sets.
///
/// v99 -> v100 (M47.2): the `OwnerOverrides` and `FactionCrimeGold` resource
/// columns.
///
/// v100 -> v101 (M47.2): the `AnimationEventRegistrations` resource column
/// (`RegisterForAnimationEvent`).
///
/// v101 -> v102 (M47.2): the `DestructionStates` resource column
/// (`DamageObject`, `SetDestroyed`).
///
/// v102 -> v103 (M47.2): `Effect::Activate` gained `native_only`
/// (`Activate(akActivator, true)`); queued fragment tails serialize `Effect`s.
///
/// v103 -> v104 (M47.2): `MapMarkers` gained the star-map-visible set
/// (`SetMarkerVisibleOnStarMap`).
///
/// v104 -> v105 (#5858): `Bleedout.remaining_secs` became `Option<f32>`
/// (`None` = no recovery time). It was `f32::INFINITY` without
/// `BleedoutRules`, which JSON writes as `null` and the load rejected.
///
/// v105 -> v106 (#5859): `ReferenceState` gained the required `bleedout`
/// field, so an actor evicted mid-bleedout comes back still down.
///
/// v106 -> v107 (#5916): `LevelUpPoints` gained the required `pool_picks`
/// field (Skyrim's banked Health / Magicka / Stamina picks), so a level rolled
/// by a scripted skill advance no longer loses its pool pick.
///
/// v107 -> v108 (#5913): `Effect::AddItem` and `Effect::PlayerCaps` gained the
/// required `silent` field (`abSilent`), so a queued fragment tail keeps
/// whether its scripted add to the player raises a pickup notice.
///
/// v108 -> v109 (M47.3 phase 2): `ObScriptQuestLocals` gained the required
/// `delays` map (a quest script's `SetQuestDelay` interval), so a quest that
/// slowed or sped its own script no longer snaps back to the default on a load.
///
/// v109 -> v110 (M47.3 phase 2): a new component column, `ScriptPackage` (the
/// package an ObScript `AddScriptPackage` gave an actor), so an actor sent on a
/// script package reloads still on it.
///
/// v110 -> v111 (M47.3 ObScript runtime close-out): new saved columns — `PipBoyNotes`, `KillRecords`,
/// `ForcedWeather` and `CellVisits` (resources), `WeaponDrawn`, `IgnoreCrime` and `ActiveMagicEffects`
/// (components) — so notes, who killed whom, a forced weather, when each cell was last entered, an
/// actor's drawn weapon and ignore-crime flag, and the effects running on an actor survive a load.
///
/// v111 -> v112 (#6050): new saved resource columns — the ObScript ledger (fame, bounty, faction
/// crime flags, known topics, dispositions and the `Set...` values) and the New Vegas
/// `ChallengeState` — so a challenge's progress and a script's reputation bookkeeping survive a
/// load. The registry fingerprint already refused a v111 save written before these columns, so the
/// bump changes the error a player sees (a named version skew), not what loads.
///
/// v112 -> v113 (#4256): `Material` gained the required `source_shader_type` field (the authored
/// `BSLightingShaderType`, kept apart from the glass-reassignable `material_kind`), so a v112
/// snapshot's `Material` column no longer decodes.
///
/// v113 -> v114 (#6071, #6072, #6073): the parked `ReferenceState` gained the
/// required `script_package` (an ObScript `AddScriptPackage` slot) and
/// `corpse_pose` (where a corpse died) fields, and `PersistentReferenceStates`
/// the required `scripts` rows (a reference's `TwoStateActivator` and
/// `ScriptVariables`), so an evicted reference keeps its script state, its
/// script package and its corpse's position.
///
/// v114 -> v115 (#6085): the parked `ReferenceState` gained the required `magic_effects` (the actor's
/// `ActiveMagicEffects`, parked with its `ActorValues` so a Recover effect's pending revert survives),
/// `weapon_drawn` and `ignore_crime` fields, and `ScriptState` the required `timer` and `rumble`
/// fields, so a pre-v115 store no longer decodes.
///
/// v115 -> v116 (#6237): the `RigidBodyData` column is gone (its rows were
/// collision entities the live load can never resolve, one per resident
/// collider) and the `ReferenceMotionTypeState` resource joined, so a
/// script's `SetMotionType` survives a load; the registry schema changed.
///
/// v116 -> v117 (#6190): `ObScriptLedger` lost the `known_topics`, `quest_objects`,
/// `disposition_mods` and `item_values` columns (their commands now decline; nothing read them back),
/// so a v116 ledger no longer decodes.
///
/// v117 -> v118 (Oblivion jail): `ObScriptLedger` gained the required `stolen_goods` (what the player
/// holds by theft), `evidence` (what the law confiscated) and `jail` (the sentence being served) fields,
/// so a v117 ledger no longer decodes.
///
/// v118 -> v119 (crime knowledge): the `CrimeKnowledge` resource joined the registry (who knows of
/// which crime), so a v118 save has no record of it and the schema no longer matches.
///
/// v119 -> v120 (words of power): the `KnownWords` resource joined the registry (which words of power
/// the player has obtained, `Game.TeachWord` / `UnlockWord`), so a v119 save has no record of it and the
/// schema no longer matches.
///
/// v120 -> v121 (node reset window): `SmNodeRuntime` gained the required `last_node_fire_hours` (when a
/// Story Manager node last started a quest, for the node-level `HNAM` window), so a v120 node record no
/// longer decodes.
///
/// v121 -> v122 (item quality): `ItemInstance` gained the required `quality` (the Skyrim tempering level), so
/// a v121 item instance no longer decodes.
///
/// v122 -> v123 (#6759): a new component column, `FactionReputation` (the player's per-faction
/// fame/infamy from `AddReputation` / `SetReputation`), so a reputation earned by a quest script
/// survives a load instead of resetting to Neutral.
///
/// v123 -> v124 (VATS-LIMB-008/-009): a new component column, `DismemberRecord` (which body locations an
/// actor has lost and where its killing blow landed), so a v123 save has no record of it and the schema no
/// longer matches.
///
/// v124 -> v125 (New Vegas new game): a new component column, `CharacterIdentity` (the name, sex and race
/// the player chose in character creation), so a v124 save has no record of the choices and the schema no
/// longer matches; and the saved `ActiveEffect` gained the required `suspended` flag (a recovered value
/// given back while the effect's own conditions fail).
///
/// v125 -> v126 (XCT-LOC-003, #6852): a new resource column, `ActorRelocations` (the cell and pose of each actor
/// that has moved out of its home cell), so a v125 save cannot say where a moved actor is and the schema no
/// longer matches.
///
/// v126 -> v127 (XCT-OFF-001, #6854): the saved `ActorRelocations` gained the required `journeys` map (the
/// actors travelling offscreen toward another space, with their arrival time), so a v126 save's ledger no
/// longer has the column's shape.
///
/// v127 -> v128 (BIK-REQ-002 / BIK-PRES-006, #6858): the saved `Effect` enum gained `PlayBink` (Papyrus
/// `Game.PlayBink`) and a queued fragment continuation's resume condition gained `MovieEnded` (a script
/// frozen until its movie ends), so a v127 continuation queue no longer has the column's shape.
///
/// v128 -> v129 (#6778): `EquipmentSlots::occupants` grew from 32 to 64 biped slots for Starfield's
/// 64-bit `BO64` mask (a spacesuit layer in bits 32-63, worn together with the clothing layer), so a
/// v128 save's 32-entry array no longer has the column's shape.
///
/// v129 -> v130 (M65, SNK-SAVE-001): a new component column, `Sneaking` (the player's sneak stance), so a
/// v129 save has no record of the stance and the schema no longer matches.
///
/// v130 -> v131 (M65, SNK-DET-014): `ActorControlState` gained the required
/// `not_shown_on_stealth_meter` (Papyrus `SetNotShowOnStealthMeter`), so a v130
/// save's column lacks the field, and the saved `Effect` gained
/// `SetNotShowOnStealthMeter`.
///
/// v131 -> v132 (#6944): a new component column, `SpeakingLine` (the line an ObScript `Say` / `SayTo`
/// made an actor say), so a save taken mid-line finishes the line after a load and runs its End
/// result script; a v131 save has no such column and the schema no longer matches.
///
/// v132 -> v133 (OAI-SAVE-001 / OAI-SAVE-002): actor-value references in
/// actor values, vitals, restorations, active effects, skill progress and
/// parked references use portable plugin/local pairs instead of session slots;
/// actor-value view aliases and both of their source keys are pairs as well.
///
/// v133 -> v134 (M48 GUI-EVT-001, #6668): the `MenuEventRegistrations` resource column
/// (`RegisterForMenuOpenCloseEvent`), so a v133 snapshot has no record of a script's
/// registrations and the schema no longer matches.
///
/// v134 -> v135 (M48 GUI-PAGE-003, #6667): `Effect::ShowAppearanceMenu`, Fallout 4's
/// `ShowRaceMenu` appearance modes, joins the effects a saved fragment continuation serializes.
///
/// v135 -> v136 (#7044): `ActorValue` gained the required `stored` layer, what a level-up accumulates into an
/// actor value (Oblivion's per-level Health gain), so every saved `ActorValues` row carries one more field.
///
/// v136 -> v137 (#7050, OSL-SAVE-001): a new component column, `SkillUseLevel` (the player's Oblivion
/// skill-use level tallies: the major increases and each attribute's rank-ups since the last level-up), so a
/// v136 snapshot has no such column and the schema no longer matches.
///
/// v137 -> v138 (#7052, OSL-SAVE-001): `SkillUseLevel` gained the required `pending` (the levels earned and not
/// yet taken, each with its frozen attribute tallies and its picks), so a v137 snapshot's column lacks the field.
///
/// v138 -> v139 (#6941): the saved `ActiveEffect` gained the required `effect_index` (its position in the spell's effect
/// list), so a v138 save's effects lack the field and could not say which of a spell's same-`MGEF` effects they are.
///
/// v139 -> v140 (#7079, PSC-RDY-004): a new component column, `ReadiedSpell` (the player's readied spell, one optional
/// spell FormID), so a v139 snapshot has no such column and the schema no longer matches.
///
/// v140 -> v141 (#7055, BOW-AMM-002): a new component column, `EquippedAmmo` (the player's equipped arrow type, one
/// optional `AMMO` FormID), so a v140 snapshot has no such column and the schema no longer matches.
///
/// v141 -> v142 (#6670, LMC-ID-007 / LMC-SAV-001): a new resource column, `SessionProfile` (the profile the save was
/// made with: plugins with their content hashes, mod roots, extensions, grants, record policy and fingerprint), so a
/// v141 snapshot has no such column and the schema no longer matches.
///
/// v142 -> v143 (#7309): `ObScriptLedger` lost its `forms` column (the form a `Set...` command was given, which
/// nothing read back; those commands now decline), so a v142 ledger carries a field this one does not have.
///
/// v143 -> v144 (#7348): `CharacterIdentity` gained the required `class_form_id` (the class a script's `SetClass`
/// gave the player, which `Background` does not save), so a v143 identity row lacks a field this one requires.
///
/// v144 -> v145 (#6676, LMC-SAV-002..004): the FormIDs of `Inventory`, `EquippedWeapon`, `EquippedAmmo`, `Perks`,
/// `FactionReputation`, `CharacterIdentity` (its race and class), `SpellList` and `ReadiedSpell` are saved as stable plugin-and-object
/// identities (`byroredux_core::stable_form_id`) instead of session-global numbers, so a v144 row's numbers would be
/// read as whatever form the current load order gives them.
///
/// v145 -> v146 (#6676, LMC-SAV-002..004, slice 2): every other saved FormID the post-reload restore reads is saved as
/// a stable identity: the quest, story, alias, ledger, crime, registration, cinematic and reference-state columns
/// (maps keyed by FormID become `[key, value]` lists; `QuestFormId` itself is stable), the active-effect and parked
/// reference codecs, script-instance properties, and the reference variables kept as `f32` halves (quest locals,
/// `ScriptVariables`, which now also lists its reference pairs). A v145 row's numbers and object keys do not decode.
///
/// v146 -> v147 (#6676, LMC-SAV-002..004, slice 3): the six ledgers the live load restores before its cell reload
/// (`ReferenceEnableState`, `ReferenceLockState`, `ReferenceScriptState`, `ScriptedFactionChanges`,
/// `ReferenceMotionTypeState`, `ActorRelocations`) save their FormIDs as stable identities too, now that the load
/// reloads the session's own plugins; a v146 ledger's numbers would be read as other forms.
///
/// v147 -> v148 (Hand Equipment PRD, #7398): `EquipmentSlots` gained `left_hand`, the left hand's
/// one-handed weapon, a required field; a v147 row has no record of what the left hand held.
///
/// v148 -> v149 (Hand Equipment PRD, #7399): `EquipmentSlots` gained `left_spell` and `right_spell`, the
/// spells readied in each hand (stable FormIDs, required fields), and the saved `Effect::EquipItem`
/// gained `left` (`EquipItemEx`'s hand); a v148 row has neither.
///
/// v149 -> v150 (LMC Q5): the saved `StorageUtilValues` resource (PapyrusUtil `StorageUtil`'s form-keyed values,
/// keyed by plugin-and-id text) and the saved `JcHeap` (JContainers' objects); a v149 save has neither.
///
/// v150 -> v151 (LMC-SCR-004): the saved `InputEventRegistrations` resource (SKSE's and F4SE's key, control and menu
/// registrations, which their co-saves keep); a v150 save has none.
///
/// v151 -> v152 (LMC-SCR-004): the saved `ModEventRegistrations` resource (SKSE's mod-event registrations, which its
/// co-save keeps); a v151 save has none.
///
/// v152 -> v153 (LMC-SCR-004): the saved `VmModEventBuilders` resource (the `ModEvent` handle builders SKSE's object
/// storage keeps in its co-save); a v152 save has none.
///
/// v153 -> v154 (#7546): each record of the saved `CreatedReferences` gained `instance`, a dropped item's
/// `ItemInstance`. A v153 build would accept a newer save and lose it. The same refusal covers
/// `ItemInstance.condition`, which joined the saved `ItemInstancePool` under v153 without a bump.
///
/// v154 -> v155 (#7589): the saved `ObScriptLedger` lost its `evidence` column. Confiscated goods now reach the
/// jail's chest within the confiscation, so nothing waits to be delivered.
///
/// v155 -> v156 (#7695): a new component column, `ForceGreetDirective` (the greeting a script's
/// `StartConversation`, the crime alarm or the guard rush sent an actor to open), so a save taken while the
/// greeter walks up keeps it; a v155 save has no such column and the schema no longer matches.
///
/// v156 -> v157 (crafting-support PRD, #7658, CRFT-SAVE-001/002): `ItemInstance` gained `mods`, the Fallout 4
/// object modifications installed on a copy (stable FormIDs, a required field); a v156 row has no record of them.
///
/// v157 -> v158 (hair-shading PRD, #7775, HAIR-CLS-001): `Material` gained the required `hair` class, so a
/// v157 snapshot's `Material` column no longer decodes.
///
/// v158 -> v159 (#7811): a new resource column, `LeveledActorPicks` (the actor each placed leveled-actor reference
/// generated, stable FormIDs). Without it a reload picks again at the player's current level.
///
/// v159 -> v160 (#7805): the Fallout 3 / New Vegas player's skill base is now re-derived from SPECIAL every
/// frame, and level-up points live in the `stored` layer. A v159 save holds them in `base`, where the first
/// refresh would erase them.
///
/// v160 -> v161 (#7824): each parked `ReferenceState` row gained `additions_only`, a required field marking a row
/// parked from a still-disabled reference, whose inventory and values are what scripts added to it and are
/// laid over the authored ones on respawn instead of replacing them. A v160 row cannot say which kind it is.
///
/// v161 -> v162 (#7857): a new resource column, `StreamStateSnapshots` (the package progress of evicted actors: a
/// finished errand or escort, a pending scripted greeting; stable FormIDs). A v161 save never held it, so an actor
/// evicted when it was taken would run its finished package again.
///
/// v162 -> v163 (#7659): a new resource column, `ResearchState` (what each Starfield research project has been
/// given and which are complete; stable FormIDs). A v162 save never held it.
///
/// v163 -> v164 (#7664): `QuestAliasInjectionState` gained the required `taken_quest_objects`, the quest objects
/// the player picked up (stable FormIDs). A v163 save cannot tell them from ordinary copies.
///
/// v164 -> v165 (#7844): `ObScriptLedger` gained the required `known_topics` (Oblivion's known-topics list:
/// `AddTopic` and a spoken INFO's `NAME` "Add Topics" row), so a v164 ledger no longer decodes.
///
/// v165 -> v166 (#7951): the field-by-field identity catalog found four plugin-record keys still written as raw
/// session FormIDs: `ActorBaseProtectionOverrides` (base map key), `AnimArchetypeOverrides` (actor key and
/// archetype keyword), and `VmStored::Form` / `VmStored::Alias.quest` / `VmFrame.owner` (saved VM suspension
/// state and event arguments). They now go through `byroredux_core::stable_form_id` and an absent plugin reads
/// as the null form (or drops the map entry), so a v165 row's raw slot number would be misread under another
/// load order; `FORMAT_MAJOR` rejects it rather than aliasing.
pub const FORMAT_MAJOR: u16 = 166;
/// Additive-format version. Bumped when fields are added compatibly.
pub const FORMAT_MINOR: u16 = 0;

/// Fixed header size in bytes (everything before the payload).
const HEADER_LEN: usize = 32;

/// The serialised world state.
///
/// Columns and resources are keyed by the stable registry name, so their
/// outer names serialize in order. Component rows are separately sorted by
/// entity id. Resource values use their own `Serialize` implementations;
/// nested `HashMap`/`HashSet` iteration can vary between runs, so the whole
/// payload is not guaranteed deterministic for equal logical state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    /// The entity-id high-water mark at save time. Restored verbatim so
    /// later spawns stay monotonic and saved inter-entity references stay
    /// valid without remapping.
    pub next_entity: u32,
    /// `StringPool` dump in symbol order — re-interning this exact
    /// sequence reproduces every `FixedString` symbol the components
    /// reference.
    pub strings: Vec<String>,
    /// One column per component type: `name → [[entity, value], …]`.
    pub components: BTreeMap<String, serde_json::Value>,
    /// One blob per saved resource: `name → value`.
    pub resources: BTreeMap<String, serde_json::Value>,
}

impl Snapshot {
    /// Total live component rows across all columns — a cheap size/sanity
    /// signal for logging.
    pub fn row_count(&self) -> usize {
        self.components
            .values()
            .map(|v| v.as_array().map_or(0, |a| a.len()))
            .sum()
    }
}

/// Wrap a [`Snapshot`] in the versioned, CRC-protected binary container.
///
/// `schema_fpr` is [`SaveRegistry::schema_fingerprint`](crate::SaveRegistry::schema_fingerprint)
/// — stored so [`decode`] can refuse a save written against a different
/// type set.
pub fn encode(snapshot: &Snapshot, schema_fpr: u64) -> Result<Vec<u8>, SaveError> {
    let payload = serde_json::to_vec(snapshot).map_err(|source| SaveError::Serde {
        column: "<snapshot>".to_string(),
        source,
    })?;
    let crc = crc32fast::hash(&payload);

    let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
    out.extend_from_slice(FORMAT_MAGIC);
    out.extend_from_slice(&FORMAT_MAJOR.to_le_bytes());
    out.extend_from_slice(&FORMAT_MINOR.to_le_bytes());
    out.extend_from_slice(&schema_fpr.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Validate the container and return the contained [`Snapshot`].
///
/// `expected_fpr` is the live registry's fingerprint; a mismatch is
/// refused ([`SaveError::SchemaMismatch`]) since no migrator chain exists
/// yet. Checks run header-first so a truncated/corrupt/version-skewed
/// file fails before any JSON parse.
pub fn decode(bytes: &[u8], expected_fpr: u64) -> Result<Snapshot, SaveError> {
    if bytes.len() < HEADER_LEN {
        return Err(SaveError::Truncated(bytes.len(), HEADER_LEN));
    }
    if &bytes[0..8] != FORMAT_MAGIC {
        return Err(SaveError::BadMagic);
    }
    let major = u16::from_le_bytes([bytes[8], bytes[9]]);
    if major != FORMAT_MAJOR {
        return Err(SaveError::UnsupportedVersion {
            found: major,
            supported: FORMAT_MAJOR,
        });
    }
    // minor (bytes[10..12]) is advisory — a newer minor still loads; serde
    // default-fills any field this engine's `Snapshot` doesn't carry.
    let file_fpr = u64::from_le_bytes(bytes[12..20].try_into().unwrap());
    if file_fpr != expected_fpr {
        return Err(SaveError::SchemaMismatch {
            file: file_fpr,
            engine: expected_fpr,
        });
    }
    let stored_crc = u32::from_le_bytes(bytes[20..24].try_into().unwrap());
    let payload_len = u64::from_le_bytes(bytes[24..32].try_into().unwrap()) as usize;

    let payload_end = HEADER_LEN
        .checked_add(payload_len)
        .ok_or(SaveError::Truncated(bytes.len(), usize::MAX))?;
    if bytes.len() < payload_end {
        return Err(SaveError::Truncated(bytes.len(), payload_end));
    }
    let payload = &bytes[HEADER_LEN..payload_end];

    let computed_crc = crc32fast::hash(payload);
    if computed_crc != stored_crc {
        return Err(SaveError::CrcMismatch {
            stored: stored_crc,
            computed: computed_crc,
        });
    }

    serde_json::from_slice(payload).map_err(|source| SaveError::Serde {
        column: "<snapshot>".to_string(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #5459 — the bump ledger above this module must be contiguous and
    /// reach the current `FORMAT_MAJOR`: every step `vN -> vN+1` present
    /// in order, starting wherever the ledger begins, ending at
    /// `v(FORMAT_MAJOR - 1) -> vFORMAT_MAJOR`. A bump that edits only the
    /// constant (as `14cff35ae` did for v33) leaves a hole this test
    /// fails on, instead of the ledger silently drifting a version — or,
    /// by now, ninety — behind.
    #[test]
    fn the_bump_ledger_is_contiguous_and_current() {
        let source = include_str!("snapshot.rs");
        let entries: Vec<(u16, u16)> = source
            .lines()
            .filter_map(|line| {
                let line = line.trim_start_matches('/').trim();
                let (from, to) = line.split_once(" -> ")?;
                if !from.starts_with('v') || !to.starts_with('v') {
                    return None;
                }
                let digits: String = to[1..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                Some((from[1..].parse().ok()?, digits.parse().ok()?))
            })
            .collect();
        assert!(
            entries.len() > 1,
            "the ledger parse found nothing — the comment format changed"
        );
        for pair in entries.windows(2) {
            assert_eq!(
                pair[0].1, pair[1].0,
                "ledger hole: v{} -> v{} is followed by v{} -> v{}",
                pair[0].0, pair[0].1, pair[1].0, pair[1].1
            );
            assert_eq!(pair[0].0 + 1, pair[0].1, "non-step entry v{} -> v{}", pair[0].0, pair[0].1);
        }
        let last = entries.last().unwrap();
        assert_eq!(
            last.1, FORMAT_MAJOR,
            "the ledger stops at v{} while FORMAT_MAJOR is {FORMAT_MAJOR}",
            last.1
        );
    }

    fn sample() -> Snapshot {
        let mut components = BTreeMap::new();
        components.insert(
            "Transform".to_string(),
            serde_json::json!([[0, {"x": 1.0}]]),
        );
        Snapshot {
            next_entity: 7,
            strings: vec!["scene root".into(), "bip01".into()],
            components,
            resources: BTreeMap::new(),
        }
    }

    #[test]
    fn round_trips_through_container() {
        let snap = sample();
        let bytes = encode(&snap, 0xABCD).unwrap();
        let back = decode(&bytes, 0xABCD).unwrap();
        assert_eq!(back.next_entity, 7);
        assert_eq!(back.strings, snap.strings);
        assert_eq!(back.row_count(), 1);
    }

    #[test]
    fn rejects_bad_magic() {
        let mut bytes = encode(&sample(), 1).unwrap();
        bytes[0] = b'X';
        assert!(matches!(decode(&bytes, 1), Err(SaveError::BadMagic)));
    }

    #[test]
    fn rejects_truncated() {
        let bytes = encode(&sample(), 1).unwrap();
        assert!(matches!(
            decode(&bytes[..20], 1),
            Err(SaveError::Truncated(20, HEADER_LEN))
        ));
    }

    #[test]
    fn rejects_payload_truncation() {
        let bytes = encode(&sample(), 1).unwrap();
        // Drop the last payload byte — header says more than is present.
        let chopped = &bytes[..bytes.len() - 1];
        assert!(matches!(
            decode(chopped, 1),
            Err(SaveError::Truncated(_, _))
        ));
    }

    #[test]
    fn detects_crc_corruption() {
        let mut bytes = encode(&sample(), 1).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        assert!(matches!(
            decode(&bytes, 1),
            Err(SaveError::CrcMismatch { .. })
        ));
    }

    #[test]
    fn rejects_schema_mismatch() {
        let bytes = encode(&sample(), 0x1111).unwrap();
        assert!(matches!(
            decode(&bytes, 0x2222),
            Err(SaveError::SchemaMismatch {
                file: 0x1111,
                engine: 0x2222
            })
        ));
    }

    #[test]
    fn rejects_major_version_skew() {
        let mut bytes = encode(&sample(), 1).unwrap();
        // Bump the stored major past what the engine supports.
        let bad = (FORMAT_MAJOR + 1).to_le_bytes();
        bytes[8] = bad[0];
        bytes[9] = bad[1];
        // CRC is over the payload only, so the header edit doesn't trip CRC.
        assert!(matches!(
            decode(&bytes, 1),
            Err(SaveError::UnsupportedVersion { .. })
        ));
    }
}
