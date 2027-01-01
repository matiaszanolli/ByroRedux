//! #5804 — the `ConditionFunction` catalog, split out of `condition.rs`
//! (see that hub's module docs for the evaluator overview).
//!
//! The enum below carries the per-function documentation; everything the
//! six former exhaustive `match` blocks knew — index, canonical name, and
//! the four boolean classifications — is stated ONCE in the [`ROWS`]
//! table, and the accessors derive from it. The exhaustive-match
//! guarantee those blocks got from the compiler is recovered by
//! `rows_cover_every_variant_exactly_once_in_catalog_order` below.

use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::world::World;
use byroredux_plugin::esm::reader::GameKind;

/// Identifier for a condition function. Wraps the raw u32 function
/// index from `Condition.function_index` with a typed constructor so
/// the dispatcher's `match` is exhaustive against the known catalog.
///
/// New functions land by adding a variant, a [`ROWS`] row and a match arm in
/// [`evaluate_function`]. Unknown indices fall through to
/// [`Self::Unknown`] which evaluates to `0.0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConditionFunction {
    /// `GetActorValue(avif_form_id) → f32`. Reads the Run-On's composed value
    /// for the `param_1` actor value from its `ActorValues` component
    /// (`ActorValue::current`), or 0.0 when the actor carries
    /// no such value (#1663). `param_1` is the global-space AVIF FormID.
    /// FO3 / FNV / Skyrim function index **14**. Only the engine-built
    /// conditions and FO4+ authoring carry an AVIF FormID: an *authored*
    /// condition on Oblivion / FO3 / FNV / Skyrim stores an actor-value enum
    /// code; [`condition_actor_value_form`](crate::actor_value_names::condition_actor_value_form)
    /// translates it to the loaded AVIF at evaluation (#5989), and
    /// [`is_modeled`](super::is_modeled) reports it unmodeled where it cannot
    /// (an index the installed actor values lack; Oblivion's resolve through
    /// the engine-supplied roster).
    GetActorValue,
    /// `GetQuestRunning(quest_form_id) → f32`. 1.0 while the quest is
    /// running or started in `QuestStageState`. FO3/FNV/Skyrim index
    /// **56**. One of the #5380 SM-vocabulary trio.
    GetQuestRunning,
    /// `GetGlobalValue(global_form_id) → f32`. The GLOB's current
    /// value from the `Globals` resource. FO3/FNV/Skyrim index **74**.
    GetGlobalValue,
    /// `GetRandomPercent() → f32`. An integer in [0, 99] — rides the SM's seeded RNG
    /// when installed. FO3/FNV/Skyrim index **77**.
    GetRandomPercent,
    /// `GetDistance(target_form_id) → f32`. Squared-distance reduces
    /// to a single sqrt at evaluation time. FO3 / FNV / Skyrim index **1**.
    GetDistance,
    /// `GetDead → f32`. Returns 1.0 while the Run-On actor carries the
    /// sparse `Dead` lifecycle marker, otherwise 0.0. FO3 / FNV / Skyrim
    /// function index **46**.
    GetDead,
    /// `GetScriptVariable(reference, variable)` (Oblivion / FO3 / FNV index **53**).
    /// The placed reference's object script maps the 1-based SLSD slot to a
    /// name in its saved ScriptVariables. An unwritten local starts at zero.
    GetScriptVariable,
    /// `GetStage(quest_form_id) → f32`. Looks up the current stage
    /// for `param_1` quest in the `QuestStageState` resource.
    /// FO3 / FNV / Skyrim index 58.
    GetStage,
    /// `GetQuestVariable(quest, variable) → f32` (Oblivion / Fallout 3 / New Vegas
    /// index **79**; Fallout 4 and Starfield use 79 for `WouldBeStealing`, so the
    /// evaluator passes it there rather than misread it, and Skyrim's takes a
    /// string name this decoder does not carry, so it passes too). Reads the
    /// quest script's local `variable` (its 1-based `SLSD` slot, `param_2`) from
    /// [`crate::obscript_quests::ObScriptQuestLocals`]: what the quest script's
    /// own GameMode runs left, 0 until one assigns it.
    GetQuestVariable,
    /// `GetStageDone(quest_form_id, stage) → f32`. Returns 1.0 if
    /// `stage` (param_2) for `quest_form_id` (param_1) has been
    /// reached at any point, 0.0 otherwise. Bethesda's standard
    /// idempotency primitive for "this quest milestone has fired
    /// before." FO3 / FNV / Skyrim index 59.
    GetStageDone,
    /// `GetInCell(cell_form_id) → f32`. Follows the Run-On entity's
    /// `CellRoot` to the root's global-space `CellFormId` and returns 1.0 on
    /// an exact match. FO3 / FNV / Skyrim function index **67**.
    GetInCell,
    /// `GetFactionRank(faction_form_id) → f32`. Reads the Run-On actor's
    /// `FactionRanks` component: the integer rank when the actor is in
    /// the faction, else -1 (Bethesda's "not in faction" sentinel — also
    /// returned when the actor carries no `FactionRanks`).
    /// FO3 / FNV / Skyrim index **73**.
    GetFactionRank,
    /// `GetInFaction(faction_form_id) → f32`. Boolean membership probe
    /// off the same `FactionRanks` component as `GetFactionRank`: 1.0
    /// when the actor holds any rank in `param_1`'s faction, 0.0
    /// otherwise. Function index **71** on Skyrim (6 904 corpus uses, every
    /// `param_1` a FACT), and also on FO3 (2 450 uses) and FNV (3 535) where
    /// 71 is `GetInFaction` too (#5996).
    GetInFaction,
    /// Whether the run-on actor's current package offers services.
    GetOffersServicesNow,
    /// `GetLevel → f32`. The Run-On actor's character level from its
    /// `CharacterLevel` component (0.0 when absent). No parameter.
    /// FO3 / FNV / Skyrim index **80**.
    GetLevel,
    /// `GetEquipped(item_form_id) → f32`. Returns 1.0 when an inventory
    /// stack matching `param_1` occupies at least one biped equipment slot on
    /// the Run-On actor. Skyrim function index **182**.
    GetEquipped,
    /// `GetXPForNextLevel → f32`. The experience required for the actor's
    /// next level, from the per-game `CharacterRuleset`'s `LevelingModel`
    /// (`xp_to_next(level)`); 0.0 without the ruleset resource. No parameter.
    /// The first runtime consumer of the leveling model. FNV index **533**.
    GetXPForNextLevel,
    /// `IsSceneActionComplete(scene_form_id, action_index) → f32`. Returns
    /// 1.0 after the named action completes during the scene's current run,
    /// including after the action has left the active set. Skyrim function
    /// index **550**.
    IsSceneActionComplete,
    /// `HasLoaded3D → f32`. ByroRedux instantiates a reference's spatial 3D
    /// state as a `GlobalTransform`; returns 1.0 while that component is live.
    /// Skyrim function index **555**.
    HasLoaded3D,
    /// `GetIsClass(class_form_id) → f32`. 1.0 when the Run-On actor's
    /// `Background.class_form_id` matches `param_1` (a `CLAS` FormID), else
    /// 0.0 (also 0.0 without `Background`). FO3 / FNV / Skyrim index **68**.
    GetIsClass,
    /// `GetIsRace(race_form_id) → f32`. 1.0 when the Run-On actor's
    /// `Background.race_form_id` matches `param_1` (a `RACE` FormID), else
    /// 0.0 (also 0.0 without `Background`). FO3 / FNV / Skyrim index **69**.
    GetIsRace,
    /// `GetIsID(base_form_id) → f32`. Returns 1.0 when the Run-On's base
    /// object (`SceneAliasCandidate::base_form_id`) matches `param_1`, 0.0
    /// otherwise — "is this actor an instance of that NPC_?", the common
    /// INFO speaker gate. Not a placed-reference test (#5041). FO3 / FNV /
    /// Skyrim index **72**.
    GetIsID,
    /// `HasPerk(perk_form_id) → f32`. Reads the Run-On actor's ranked `Perks`
    /// component: 1.0 when `param_1` has a positive rank, 0.0 otherwise
    /// (also 0.0 when the actor carries no `Perks`). Index **449** (FO3 / FNV),
    /// **448** (Skyrim) — both map here.
    HasPerk,
    /// New Vegas CTDA 586: the saved Hardcore selection.
    IsHardcore,
    /// Skyrim CTDA 659 `EPTemperingItemIsEnchanted` (xEdit): 1.0 while the item being tempered carries an
    /// object effect. Read by the tempering recipes' gate (`item is not enchanted OR HasPerk
    /// ArcaneBlacksmith`) from [`crate::tempering::TemperingItem`], which the improve action sets.
    EpTemperingItemIsEnchanted,
    /// CTDA 749 `ModdedItemHasKeyword(keyword)` (xEdit, Skyrim / Fallout 4 / Fallout 76 / Starfield): 1.0 while the
    /// item a modification is being judged for carries the keyword, read from [`crate::modded_item::ModdedItem`],
    /// which the modify action sets (crafting-support PRD CRFT-GATE-005).
    ModdedItemHasKeyword,
    /// CTDA 507 `GetPerkRank(perk)` (xEdit `wbDefinitionsSF1.pas`): the Run-On actor's rank in `param_1`, 0
    /// without the perk. Starfield only.
    GetPerkRank,
    /// CTDA 874 `IsResearchComplete(project)` (xEdit `wbDefinitionsSF1.pas`): 1.0 once the research project
    /// `param_1` (`RSPJ`) is complete ([`crate::research::ResearchState`]). Starfield only.
    IsResearchComplete,
    /// `GetReputation(reputation_form_id, axis) → f32`. The Run-On actor's
    /// raw Fame/Infamy with `param_1` (a FNV `REPU` FormID) from its
    /// `FactionReputation` component; `param_2` selects the axis
    /// (`1` = Fame, else Infamy — the console convention), 0.0 if unknown.
    /// **FNV-only**, function index **573**.
    GetReputation,
    /// `GetReputationThreshold(reputation_form_id, axis) → f32`. The Range
    /// `0..=3` band the actor's Fame/Infamy (axis per `param_2`) falls into,
    /// per the faction's thresholds — the gameplay-load-bearing reputation
    /// output (the wiki notes vanilla scripts that wrongly read the raw value
    /// instead). **FNV-only**, function index **575**.
    GetReputationThreshold,
    /// `GetVMScriptVariable(reference_form_id, variable_name) → f32`.
    /// Resolves the explicit object-reference parameter and reads the
    /// `CIS2`-named variable from its canonical [`crate::ScriptVariables`]
    /// component. Skyrim function index **630**.
    GetVMScriptVariable,
    /// `GetVMQuestVariable(quest_form_id, variable_name) → f32` (M47.2). The
    /// quest's numeric script variable named by `CIS2` (the backing
    /// `::Name_var` spelling) from [`crate::QuestScriptVariables`]: the
    /// scripted write, else the quest `VMAD`'s authored value, else 0.0.
    /// Skyrim / FO4 function index **629** (xEdit; no FO3/FNV function uses
    /// it).
    GetVMQuestVariable,
    /// `GetInCurrentLoc(location) → f32` (M47.2). 1.0 when the Run-On
    /// reference's current location is `param_1` or has it as a parent; run
    /// on a location (a location-alias fill), when that location's *parent*
    /// is or descends from it. Skyrim / FO4 index **359**.
    GetInCurrentLoc,
    /// `GetInCurrentLocAlias(alias) → f32` (M47.2). As
    /// [`GetInCurrentLoc`](Self::GetInCurrentLoc), against the location bound
    /// to the owning quest's location alias `param_1`. Skyrim / FO4 index
    /// **360**.
    GetInCurrentLocAlias,
    /// `LocationHasKeyword(keyword) → f32` (M47.2). 1.0 when the Run-On
    /// reference's current location carries keyword `param_1` (not its
    /// parents); run on a location, that location itself. Skyrim / FO4 index
    /// **562**.
    LocationHasKeyword,
    /// `GetIsEditorLocation(location) → f32` (M47.2). 1.0 when the Run-On
    /// reference's editor location is `param_1` or has it as a parent.
    /// Skyrim / FO4 index **565**.
    GetIsEditorLocation,
    /// `GetIsAliasRef(alias) → f32` (M47.2). 1.0 when the Run-On reference
    /// fills the owning quest's alias `param_1`. Skyrim / FO4 index **566**.
    GetIsAliasRef,
    /// `GetIsEditorLocAlias(alias) → f32` (M47.2). As
    /// [`GetIsEditorLocation`](Self::GetIsEditorLocation), against the
    /// owning quest's location alias `param_1`. Skyrim / FO4 index **567**.
    GetIsEditorLocAlias,
    /// `LocAliasIsLocation(alias, location) → f32` (M47.2). 1.0 when the
    /// owning quest's location alias `param_1` holds exactly `param_2`.
    /// Reads no Run-On. Skyrim / FO4 index **605**.
    LocAliasIsLocation,
    /// `LocationHasRefType(location_ref_type) → f32` (M47.2). 1.0 when the
    /// Run-On reference's current location (run on a location, that location)
    /// tags an enabled reference with `param_1` (`LCTN` `ACSR`/`LCSR`). Skyrim
    /// / FO4 index **563**.
    LocationHasRefType,
    /// `HasSameEditorLocAsRefAlias(alias, keyword) → f32` (M47.2). 1.0 when the
    /// Run-On reference and the owning quest's reference alias `param_1` share
    /// an editor location — or, with keyword `param_2`, the same nearest
    /// keyworded parent; run on a location, when that location (carrying the
    /// keyword) is or contains the alias's editor location. Skyrim / FO4 index
    /// **181**.
    HasSameEditorLocAsRefAlias,
    /// `GetEventData(function:member, form) → f32` (M47.2) — a Story Manager
    /// event's data. `param_1` packs an event function (low 16 bits:
    /// 0 `GetIsID`, 1 `IsInList`, 2 `GetValue`, 3 `HasKeyword`, 4
    /// `GetItemValue`) and an event member (high 16 bits: `K1` keyword,
    /// `L1` / `L2` locations, `V1` / `V2` values, `F1` form, `O1` created
    /// object), per xEdit's `wbEventFunctionAndMember`; `param_2` is the form
    /// compared. Reads the [`ConditionContext::event_data`] — outside Story
    /// Manager dispatch it is 0. Skyrim / FO4 index **576**.
    GetEventData,
    /// `GetLocationCleared(location) → f32` (M47.2): the location is cleared
    /// ([`crate::LocationClearState`]). Skyrim / FO4 index **250**.
    GetLocationCleared,
    /// `GetLocationAliasCleared(alias) → f32` (M47.2): the owning quest's
    /// location alias holds a cleared location. Skyrim / FO4 index **598**.
    GetLocationAliasCleared,
    /// `GetKeywordDataForLocation(location, keyword) → f32` (M47.2): the data a
    /// script attached to the keyword on the location, "if any. It otherwise
    /// returns 0" ([`crate::LocationKeywordData`]). Skyrim / FO4 index **606**.
    GetKeywordDataForLocation,
    /// `GetKeywordDataForAlias(alias, keyword) → f32` (M47.2): as
    /// [`GetKeywordDataForLocation`](Self::GetKeywordDataForLocation), on the
    /// location the owning quest's location alias holds. Skyrim / FO4 index
    /// **608**.
    GetKeywordDataForAlias,
    /// `GetKeywordDataForCurrentLocation(keyword) → f32` (M47.2): as
    /// [`GetKeywordDataForLocation`](Self::GetKeywordDataForLocation), on the
    /// Run-On subject's current location. Skyrim / FO4 index **651**.
    GetKeywordDataForCurrentLocation,
    /// `IsEssential() → f32` (M47.2): the subject is essential, by its base
    /// record or an Essential alias ([`crate::is_essential`]). Index **354**
    /// in every catalogued game.
    IsEssential,
    /// `IsProtected() → f32` (M47.2). Skyrim / FO4 index **476**.
    IsProtected,
    /// `IsBleedingOut() → f32` (M47.2): the subject is in bleedout. Skyrim /
    /// FO4 index **580**.
    IsBleedingOut,
    /// `GetPlayerTeammate() → f32` (M47.2): 1.0 when the subject is currently a
    /// player teammate set by Papyrus `SetPlayerTeammate` (CK *GetPlayerTeammate*,
    /// marked obsolete by the developers but "does appear to work"; Skyrim / FO4
    /// index **453**) — [`crate::FollowerState`].
    GetPlayerTeammate,
    /// `GetRelationshipRank(actor) → f32` (M47.2): the relationship rank
    /// between the subject and the parameter actor, +4 Lover … −4
    /// Archnemesis ([`crate::relationships`]). Skyrim / FO4 index **403**.
    GetRelationshipRank,
    /// `HasKeyword(keyword) → f32` (M47.2): 1.0 when the Run-On reference
    /// has the keyword — its base object's (an actor's race's too), an
    /// alias it fills, or a script's `AddKeyword` ([`crate::keywords`]).
    HasKeyword,
    /// `GetIsGhost → f32` (M47.2): 1.0 when the Run-On actor is a ghost
    /// (`SetGhost`, [`crate::ActorControlState::ghost`]).
    GetIsGhost,
    /// `GetIsPlayableRace → f32` (#5778): 1.0 when the Run-On actor's race
    /// carries the RACE *Playable* flag ([`crate::obscript_more::PlayableRaces`]),
    /// else 0.0 (also without `Background`). Index **254** in every game
    /// (xEdit `wbDefinitions*.pas`). Oblivion authors it on 308 quest-level
    /// dialogue lists.
    GetIsPlayableRace,
    /// `GetPlayerInSEWorld → f32` (#5778, Oblivion): 1.0 while the engine's
    /// Shivering Isles flag is set (CS *SetPlayerInSEWorld*; CS wiki: "used
    /// extensively by Oblivion.esm to activate/deactivate quests (and thus
    /// standard dialog)"). Reads no Run-On. Index **365** on Oblivion only, through
    /// [`OBLIVION_DIALECT`] — every later game authors 365 as `IsChild` (#6460).
    GetPlayerInSEWorld,
    /// `GetIsSex(sex) → f32` (#5778): 1.0 when the Run-On actor's base is
    /// female and `param_1` is 1, or male and `param_1` is 0
    /// ([`crate::actor_base_traits::is_female`]); 0.0 without an actor base.
    /// Index **70** in every game.
    GetIsSex,
    /// `GetIsVoiceType(voice_type_or_list) → f32` (#5750): 1.0 when the Run-On
    /// actor's voice type — its leveled base's `VTCK`
    /// ([`crate::actor_base_traits::voice_type`]) — is `param_1`, a `VTYP`, or
    /// any member of `param_1` when that is a `FLST` of voice types (CK wiki:
    /// "will also accept a FormList ... and will return true if the calling
    /// actor's voicelist appears in the supplied formlist"); 0.0 for an actor
    /// with no voice type. Index **426** on Skyrim / FO4 but **427** on FO3 / FNV
    /// — measured from the masters (the only function whose first parameter is a
    /// `VTYP`: Skyrim 4,728 / FO4 204 uses at 426, FO3 774 / FNV 16,982 at 427),
    /// so each index is foreign in the other family ([`FOREIGN_INDICES`]).
    GetIsVoiceType,
    /// `IsCommandedActor → f32` (#5750; Skyrim / FO4 index **700**, xEdit
    /// `wbDefinitionsTES5` / `FO4`): CK wiki, "Returns 1 if the subject has been
    /// raised as a zombie or was summoned by a summoning spell". The engine has
    /// no summon or reanimate mechanic, so no actor can be commanded and this
    /// answers 0.0 for every subject — a fact of the engine's state, not a
    /// default: the day a summon exists, this is where it is read. Catalogued
    /// because `DialogueGeneric`'s quest-level gate (the quest every generic
    /// greeting hangs off) is `GetIsVoiceType` and `IsCommandedActor == 0`, and a
    /// fail-closed gate with an unmodeled term declines the whole quest.
    IsCommandedActor,
    /// `GetInWorldspace(worldspace) → f32` (#5778): 1.0 when the Run-On
    /// reference is in one of `param_1`'s exterior cells, 0.0 in an interior
    /// ([`crate::cell_kind::in_worldspace`]). Index **310** in every game.
    GetInWorldspace,
    /// `GetDisabled → f32` (#6251): 1.0 while the Run-On reference is disabled,
    /// by a script or its authored initially-disabled flag through its enable
    /// parent ([`crate::fragment::reference_enabled`]). Index **35** in every game.
    GetDisabled,
    /// `GetItemCount(item) → f32` (#6251): how many of `param_1` the Run-On's
    /// inventory holds, every member of a form list counted
    /// ([`item_count`](super::eval::item_count)). Index **47** in every game.
    GetItemCount,
    /// `GetIsCreature → f32` (#6251): 1.0 when the Run-On actor is a creature
    /// (`CreatureActor`). Index **64** in every game.
    GetIsCreature,
    /// `GetDeadCount(actor_base) → f32` (#6251): how many actors of base
    /// `param_1` have died this game ([`crate::obscript_state::KillRecords`]).
    /// Reads no Run-On. Index **84** in every game.
    GetDeadCount,
    /// `GetPCIsSex(sex) → f32` (#6251): as [`GetIsSex`](Self::GetIsSex), on the
    /// player whatever the Run-On. Index **131** on Oblivion / FO3 / FNV /
    /// Skyrim; FO4 onward author 131 as `GetSceneActionPercent`
    /// ([`FOREIGN_INDICES`]).
    GetPCIsSex,
    /// `IsInCombat → f32` (#6251): 1.0 while the Run-On actor is in combat
    /// ([`crate::is_in_combat`]). Index **289** in every game.
    IsInCombat,
    /// `GetObjectiveCompleted(quest, objective) → f32` (#6251): the quest's
    /// objective `param_2` is completed ([`crate::quest_stages::QuestObjectiveState`]).
    /// Reads no Run-On. **FNV** index **420** (xEdit lists it in no other game).
    GetObjectiveCompleted,
    /// `GetObjectiveDisplayed(quest, objective) → f32` (#6251): as
    /// [`GetObjectiveCompleted`](Self::GetObjectiveCompleted), for displayed.
    /// **FNV** index **421**.
    GetObjectiveDisplayed,
    /// `GetHealthPercentage → f32` (#6251): the Run-On actor's current Health
    /// over its undamaged ceiling, 0 to 1
    /// ([`health_percentage`](super::eval::health_percentage)). FO3 / FNV index
    /// **431** (Skyrim / FO4 moved it to 430, not catalogued here); Starfield
    /// authors 431 as `GetActiveBoostDuration` ([`FOREIGN_INDICES`]).
    GetHealthPercentage,
    /// `GetQuestCompleted(quest) → f32` (#6251): the quest has completed —
    /// GECK: "does not require the quest to be running". Reads no Run-On.
    /// FO3 / FNV index **546**, Skyrim and later **543** (each `wbDefinitions*.pas`).
    GetQuestCompleted,
    /// `HasSpell(spell) → f32`: 1.0 when the Run-On actor's [`crate::SpellList`] holds `param_1`
    /// (CK *HasSpell - Actor*: whether the actor knows it, not whether it is acting on them). Skyrim
    /// and later index **264**; the earlier games author 264 as `GetBarterGold`
    /// ([`FOREIGN_INDICES`]).
    HasSpell,
    /// `IsChild → f32` (#6460): 1.0 when the Run-On actor's race carries the RACE Child flag.
    /// Index **365** on FO3 / FNV (Oblivion authors 365 as `GetPlayerInSEWorld`, see
    /// [`OBLIVION_DIALECT`]). Answered by the ObScript getter of the same index, so the dialogue
    /// gate and a script read one implementation.
    IsChild,
    /// `GetTalkedToPC → f32` (#6460): 1.0 when the Run-On actor has ever spoken to the player.
    /// FO3 / FNV and Oblivion (#6554) index **50**; the ObScript getter's body.
    GetTalkedToPC,
    /// `GetHasNote(note) → f32` (#6460): 1.0 when the player has the Pip-Boy note `param_1`. FO3 /
    /// FNV index **382**; the ObScript getter's body. Reads no Run-On.
    GetHasNote,
    /// `IsWeaponSkillType(actor value) → f32`: 1.0 when the Run-On's weapon uses the skill
    /// `param_1` names, an actor-value code. The Run-On is a weapon (GECK *IsWeaponSkillType*), or
    /// an actor, which answers for the weapon it attacks with: FNV hook 56 authors it on its Target
    /// tab, the attacker (Stonewall, Hit the Deck). FO3 / FNV and Skyrim: only their weapon decodes
    /// name the skill, see [`FOREIGN_INDICES`], and Oblivion's 109 takes no argument.
    IsWeaponSkillType,
    /// `GetWeaponAnimType → f32`: the Run-On's equipped weapon's GECK animation-type code (0 none, 1
    /// HandToHand, 2 OneHandMelee, 3 TwoHandMelee, 4 OneHandPistol, 5 TwoHandRifle, 6 TwoHandAutomatic,
    /// 7 TwoHandHandle, 8 TwoHandLauncher, 9 OneHandGrenade, 10 OneHandMine, 11 OneHandLunchboxMine) from
    /// [`crate::obscript_state::WeaponAnimTypes`]. FO3 / FNV index **108**; the same mapping the ObScript getter
    /// uses. FNV's `RunNGun` conditions on code 4.
    GetWeaponAnimType,
    /// `GetVATSValue(query, parameter) → f32` (VATS-PERK-002): a query against the VATS action being played
    /// (weapon, target, targeted part, action, distance, success, critical, fatal, ...), for camera-path
    /// conditions. FO3 / FNV index **408** (Skyrim and later author 408 as `IsKiller`). `param_1` is the query,
    /// not a form, so the load-order remap leaves it; `param_2` is a form for the queries that name one. Reads
    /// [`crate::vats_context::VatsActionContext`], 0 without one.
    GetVATSValue,
    /// `GetVATSRightAreaFree → f32` (#7725): how far the camera can move out from the VATS target's right side
    /// before something solid stops it. FO3 / FNV index **518**; Skyrim and later put other functions on 518-521,
    /// so [`ConditionFunction::from_index_in`] leaves these `Unknown` there. Reads
    /// [`crate::vats_context::VatsActionContext`], 0 without one. Camera paths only.
    GetVATSRightAreaFree,
    /// The left side's [`Self::GetVATSRightAreaFree`]. FO3 / FNV index **519**.
    GetVATSLeftAreaFree,
    /// The back's [`Self::GetVATSRightAreaFree`]. FO3 / FNV index **520**.
    GetVATSBackAreaFree,
    /// The front's [`Self::GetVATSRightAreaFree`]. FO3 / FNV index **521**.
    GetVATSFrontAreaFree,
    /// `GetVATSRightTargetVisible → f32` (#7725): how far out from the VATS target's right side a camera still
    /// sees it. FO3 / FNV index **525**; Skyrim and later put other functions on 525-528, so
    /// [`ConditionFunction::from_index_in`] leaves these `Unknown` there. No source describes it: the reading is
    /// an engine rule (`docs/engine/vats.md`). Reads [`crate::vats_context::VatsActionContext`], 0 without one.
    /// Camera paths only.
    GetVATSRightTargetVisible,
    /// The left side's [`Self::GetVATSRightTargetVisible`]. FO3 / FNV index **526**.
    GetVATSLeftTargetVisible,
    /// The back's [`Self::GetVATSRightTargetVisible`]. FO3 / FNV index **527**.
    GetVATSBackTargetVisible,
    /// The front's [`Self::GetVATSRightTargetVisible`]. FO3 / FNV index **528**. Its reference is not remapped:
    /// Skyrim and later put `IsInCriticalStage` on 528, whose `param_1` is a stage, and the remap is by raw index.
    /// No side check reads its reference.
    GetVATSFrontTargetVisible,
    /// `IsInList(form_list) → f32` (#6460): 1.0 when the Run-On actor's base is in `param_1`. FO3 /
    /// FNV index **372**; the ObScript getter's body.
    IsInList,
    /// `IsWeaponInList(form_list) → f32` (#8139): 1.0 when the Run-On actor's equipped weapon (or its
    /// bare-hand `Fists` record) is in `param_1`; FO3 / FNV index **399**. Super Slam's tab-0 conditions
    /// use it to confine its knockdown chance to melee and unarmed weapons. The other games' 399 is a
    /// different function ([`FOREIGN_INDICES`]).
    IsWeaponInList,
    /// `GetLocked → f32` (#6460): 1.0 while the Run-On reference is locked, 2.0 once a failed hack
    /// locked a terminal out or a failed pick broke a lock (#8144). FO3 / FNV and Oblivion (#6554)
    /// index **5**; the ObScript getter's body.
    GetLocked,
    /// `GetCurrentTime → f32` (#6460): the game clock's hour (4:30 am = 4.5). FO3 / FNV and
    /// Oblivion (#6554) index **18**; the ObScript getter's body. Reads no Run-On.
    GetCurrentTime,
    /// `GetInSameCell(reference) → f32` (#6460): 1.0 when the Run-On reference and `param_1` are in
    /// the same cell. FO3 / FNV and Oblivion (#6554) index **32**; the ObScript getter's body.
    GetInSameCell,
    /// `GetBaseActorValue(actor_value) → f32` (#6460): the Run-On actor's base (undamaged,
    /// unmodified) value of the actor value `param_1` names, by the GECK enum code. FO3 / FNV index
    /// **277**; the ObScript getter's body.
    GetBaseActorValue,
    /// `GetPermanentActorValue(actor_value) → f32`: the Run-On actor's value with its permanent changes
    /// and no situational ones — "no bonus from situational perks, equipped items, drugs, etc. Perks
    /// (e.g. Tag!) and items (e.g. skill books) that add permanent skill increases are included" (GECK
    /// *GetPermanentActorValue*): base + set override + permanent modifier, no temporary modifier, no
    /// damage. FO3 / FNV index **495**; `param_1` is the actor-value enum code. FNV's level-up conditions
    /// are mostly this function (every SPECIAL and skill requirement of a perk), so the level-up gate
    /// (`levelup perk`, PERK-GATE-001) reads it.
    GetPermanentActorValue,
    /// `GetDestructionStage → f32` (#6460): the Run-On object's destruction stage. FO3 / FNV index
    /// **471**; the ObScript getter's body.
    GetDestructionStage,
    /// `GetMapMarkerVisible → f32` (#6460): 0 undiscovered, 1 visible, 2 visible and travelable.
    /// FO3 / FNV index **492**; the ObScript getter's body.
    GetMapMarkerVisible,
    /// `GetDetected(actor) → f32` (#6558): 1.0 when the Run-On actor currently detects `param_1` — the
    /// engine's sight test. FO3 / FNV index **45**; the ObScript getter's body.
    GetDetected,
    /// `IsWeaponOut → f32` (#6558): 1.0 while the Run-On actor has a weapon drawn (or is in combat).
    /// FO3 / FNV index **101**; the ObScript getter's body.
    IsWeaponOut,
    /// `IsTorchOut → f32` (Hand Equipment HND-SLOT-005): 1.0 while the Run-On actor holds a torch in
    /// either hand (CK *IsTorchOut*: "a light object equipped with the 'This light can be carried' box
    /// checked"). Index **102** in every game; answered only where the hand model is (Skyrim).
    IsTorchOut,
    /// `GetSitting → f32` (#6558): the Run-On actor's sitting state (3 seated, 0 not). FO3 / FNV
    /// index **159**; the ObScript getter's body.
    GetSitting,
    /// `GetIsCurrentPackage(package) → f32` (#6558): 1.0 while the Run-On actor runs the `PACK`
    /// `param_1`. FO3 / FNV index **161**; the ObScript getter's body.
    GetIsCurrentPackage,
    /// `HasMagicEffect(base_effect) → f32` (#6558): 1.0 while an `MGEF` `param_1` is active on the Run-On
    /// reference. FO3 / FNV index **214**, answered by the ObScript getter's body; Fallout 4, Skyrim and Oblivion
    /// author the same function at 214 (`wbDefinitionsFO4.pas`, `wbDefinitionsTES5.pas`, `wbDefinitionsTES4.pas`:
    /// `HasMagicEffect`) and read the actor's active effects directly ([`has_magic_effect_is_native_in`]).
    HasMagicEffect,
    /// `GetRestrained → f32` (#6558): 1.0 while the Run-On actor is restrained (`SetRestrained`).
    /// FO3 / FNV index **244**; the ObScript getter's body.
    GetRestrained,
    /// `IsSneaking → f32` (#6558): 1.0 while the Run-On actor is in the sneak stance (only the player can be).
    /// Index **286** on every game but Fallout 76; the ObScript getter's body.
    IsSneaking,
    /// `IsInInterior → f32` (#6558): 1.0 when the Run-On reference is in an interior cell. FO3 / FNV
    /// index **300**; the ObScript getter's body.
    IsInInterior,
    /// `IsKiller(actor) → f32` (#6558): 1.0 when `param_1` killed the Run-On actor. FO3 / FNV index
    /// **409** (Skyrim / FO4 author 409 as `IsKillerObject`, a form list); the ObScript getter's body.
    IsKiller,
    /// `GetCurrentAIPackage → f32` (#6545): the package type the Run-On actor runs now (the GECK table: 0
    /// Explore … 5 Combat …). Index **110** (Oblivion, FO3, FNV); the ObScript getter's body.
    GetCurrentAIPackage,
    /// `GetIsReference(ref) → f32` (#6545): 1.0 when the Run-On reference is `param_1`. Index **136**; the
    /// ObScript getter's body.
    GetIsReference,
    /// `IsOwner(owner) → f32` (#6545): 1.0 when the Run-On object is owned by the faction or NPC `param_1`.
    /// Index **278**; the ObScript getter's body.
    IsOwner,
    /// `GetHitLocation → f32` (#6545): the body part last hit, `-1` for none — the combat model records no hit
    /// location, so the ObScript getter's body always answers `-1`. FO3 / FNV index **391** (Skyrim and later
    /// author 391 as `IsPC1stPerson`); the bridge's game gate keeps the body from answering there.
    GetHitLocation,
    /// `GetSleeping → f32` (PERK-HOOK-007): the Run-On actor's sleeping state (GECK *GetSleeping*: 0 not
    /// sleeping ... 3 is sleeping). FO3 / FNV index **49**; the ObScript getter's body, which answers 3 while
    /// the actor runs a Sleep package and 0 otherwise (the engine has no getting-ready / waking states).
    GetSleeping,
    /// `GetUnconscious → f32` (PERK-HOOK-007): 1.0 while the Run-On actor "has been set to an unconscious
    /// state using the SetUnconscious function" (GECK *GetUnconscious*). FO3 / FNV index **242**; the
    /// ObScript getter's body.
    GetUnconscious,
    /// `GetIsCreatureType(type) → f32` (PERK-HOOK-007): 1.0 when the Run-On creature is of creature type
    /// `param_1` (GECK *GetIsCreatureType*; 6 Robot, 5 Feral Ghoul, ...). FO3 / FNV index **438** (Fallout 4,
    /// Fallout 76 and Starfield author 438 as `HasKey`); the ObScript getter's body.
    GetIsCreatureType,
    /// Oblivion's `GetCrimeGold` (CTDA **116**; FO3 / FNV author 116 as
    /// `GetMinorCrimeCount`, Skyrim as `IsIntimidatedbyPlayer`, so it answers
    /// only through [`OBLIVION_DIALECT`]). The Run-On actor's bounty: the
    /// player's saved ledger value, 0 for anyone else.
    GetCrimeGold,
    /// Oblivion's `CanPayCrimeGold` (CTDA **127**; `HasBeenEaten` elsewhere):
    /// 1 when the Run-On actor holds at least their bounty in gold.
    CanPayCrimeGold,
    /// Oblivion's `GetPCFame` (CTDA **249**; `IsInDialogueWithPlayer` in
    /// Skyrim). The player's fame, whoever the Run-On is: "only the player
    /// character has fame or infamy values".
    GetPCFame,
    /// Oblivion's `GetPCInfamy` (CTDA **251**).
    GetPCInfamy,
    /// `IsGuard` (CTDA **125**, the same function in every game): 1 when the
    /// Run-On actor's class is a guard class — the `CLAS` Guard flag, which
    /// Oblivion, FO3 and FNV author ([`crate::guards`]). Unmodeled on Skyrim and
    /// later (see `FOREIGN_INDICES`), whose classes carry no such flag.
    IsGuard,
    /// `GetCrime(criminal, crime type)` (CTDA **122**, the same function in every
    /// game): 1 when `criminal` committed that crime against the Run-On actor and the
    /// actor knows of it ([`crate::crime_knowledge`]). `param_1` is the criminal's
    /// reference, `param_2` the crime type (0 Steal, 1 Pickpocket, 2 Trespass,
    /// 3 Attack, 4 Murder).
    GetCrime,
    /// Oblivion's `IsTurnArrest` (CTDA **329**; `IsFleeing` in Skyrim): "1 if
    /// the player is speaking to a guard while he has bounty on his head"
    /// (CS). The Run-On is the speaker; the player is the listener.
    IsTurnArrest,
    /// Oblivion's `GetPCExpelled(faction)` (CTDA **193**; the same function in
    /// FO3 / FNV / Skyrim, answered only for Oblivion, whose
    /// `SetPCExpelled` fills the flag): 1 when the player is expelled from
    /// the faction (the saved ledger's Expelled flag).
    GetPCExpelled,
    /// Oblivion's `IsPlayerInJail` (CTDA **171**; not a function of the later
    /// games). 1 while the player is serving a sentence ([`crate::jail`]).
    IsPlayerInJail,
    /// Skyrim-era `GetCrimeGold(faction)` (CTDA **459**; FO3 / FNV author 459 as
    /// `GetActorCrimePlayerEnemy`): "the player's current crime gold ... uses the crime gold from the
    /// calling actor's crime faction unless the factionID is specified" — the violent and
    /// non-violent parts together ([`crate::FactionCrimeGold`]). A zero `param_1` is "no faction".
    GetCrimeGoldFaction,
    /// `GetCrimeGoldViolent(faction)` (CTDA **375**): the part of the bounty from murder and assault.
    GetCrimeGoldViolent,
    /// `GetCrimeGoldNonviolent(faction)` (CTDA **376**): the part from every other crime.
    GetCrimeGoldNonviolent,
    /// Skyrim-era `CanPayCrimeGold(faction)` (CTDA **497**): whether the player holds the gold the
    /// faction's bounty asks (the Papyrus `Faction.CanPayCrimeGold`: "whether the player can pay the
    /// crime gold for this faction").
    CanPayCrimeGoldFaction,
    /// `HasLinkedRef(keyword)` (CTDA **362**): 1.0 when the Run-On reference is linked to another under `keyword`
    /// (`0`: the unkeyworded link) — a link a script set (`SetLinkedRef`), else its authored `XLKR`
    /// ([`crate::linked_refs::linked_ref`]). xEdit authors it as `HasLinkedRef(ptKeyword)` in Skyrim, Fallout 4,
    /// Fallout 76 and Starfield; Oblivion, FO3 and FNV author 362 as `GetPlayerHasLastRiddenHorse`, so
    /// [`FOREIGN_INDICES`] leaves the index alone there. Fallout 4's Encounter Manager sleep package
    /// (`EMSystemLinkToSleepPackage`) is gated on it. The CK wiki page for it is empty: a keyword of `0` is read as
    /// the unkeyworded link, as `GetLinkedRef` does, and no vanilla Fallout 4 condition authors one on a resolvable
    /// reference.
    HasLinkedRef,
    /// `GetVMScriptVariable(script, variable) → f32` as Fallout 4, Fallout 76 and Starfield author it (CTDA **660**,
    /// xEdit `ptString` × 2): the `CIS2`-named variable of the **Run-On** reference's script, `CIS1` naming the script.
    /// Skyrim's [`GetVMScriptVariable`](Self::GetVMScriptVariable) (630) instead takes the reference as `param_1`; the two
    /// conventions share xEdit's name, so this one carries its own for [`Self::from_name`]. The variable is read where
    /// Skyrim's is — the entity's [`crate::ScriptVariables`], else the saved variables of the VM's reference scripts —
    /// by its name alone: two scripts on one reference that name a variable alike share it. A Run-On Linked Reference
    /// takes its keyword from `param_3` ([`crate::linked_refs::linked_entity`]); Fallout 4's Encounter Manager sleep
    /// package tests `EMSystemTurfScript::EncounterActive_var` on the turf its actor is linked to.
    GetVMScriptVariableByScript,
    /// Function index outside the M47.1 catalog. Evaluates to 0.0
    /// (the Bethesda "unknown function safe-default" — see file-
    /// header doc-comment).
    Unknown(u32),
}

/// One catalog row: everything the six former per-variant `match` blocks
/// knew about a function, stated once (#5804). `from_index` and every
/// classification accessor walks [`ROWS`].
struct Row {
    /// The function this row describes.
    func: ConditionFunction,
    /// The CTDA function index(ices) that map to `func` — a slice because
    /// HasPerk answers to 448 (Skyrim) as well as 449 (FO3/FNV).
    indices: &'static [u32],
    /// The canonical xEdit function name (for console listing / parsing).
    name: &'static str,
    /// Whether `param_1` is a FormID — `false` for alias ids (quest-local
    /// indices, not FormIDs; GetEventData's first parameter is a
    /// function:member pair) and the no-parameter functions.
    first_param_form_id: bool,
    /// Whether the value depends on the entity the Run-On resolves to.
    reads_run_on_entity: bool,
    /// Whether the same inputs always give the same value.
    deterministic: bool,
    /// Whether the value depends on the `ConditionContext` beyond the
    /// resolved Run-On entity.
    reads_context: bool,
    /// Whether this is an identity test.
    identity_test: bool,
}

/// The whole catalog, one row per known function, in
/// [`CATALOG`](ConditionFunction::CATALOG) order; every index across rows
/// is unique.
const ROWS: &[Row] = &[
    Row { func: ConditionFunction::GetDistance, indices: &[1], name: "GetDistance", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetScriptVariable, indices: &[53], name: "GetScriptVariable", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetQuestVariable, indices: &[79], name: "GetQuestVariable", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetActorValue, indices: &[14], name: "GetActorValue", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetDead, indices: &[46], name: "GetDead", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetStage, indices: &[58], name: "GetStage", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetStageDone, indices: &[59], name: "GetStageDone", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetInCell, indices: &[67], name: "GetInCell", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetIsClass, indices: &[68], name: "GetIsClass", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: true },
    Row { func: ConditionFunction::GetIsRace, indices: &[69], name: "GetIsRace", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: true },
    Row { func: ConditionFunction::GetIsID, indices: &[72], name: "GetIsID", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: true },
    Row { func: ConditionFunction::GetFactionRank, indices: &[73], name: "GetFactionRank", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetInFaction, indices: &[71], name: "GetInFaction", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetOffersServicesNow, indices: &[255], name: "GetOffersServicesNow", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetLevel, indices: &[80], name: "GetLevel", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetEquipped, indices: &[182], name: "GetEquipped", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    // The one game-variant pair: 448 Skyrim, 449 FO3/FNV — both map to the
// same behaviour.
    Row { func: ConditionFunction::HasPerk, indices: &[448, 449], name: "HasPerk", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsHardcore, indices: &[586], name: "IsHardcore", first_param_form_id: false, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::EpTemperingItemIsEnchanted, indices: &[659], name: "EPTemperingItemIsEnchanted", first_param_form_id: false, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::ModdedItemHasKeyword, indices: &[749], name: "ModdedItemHasKeyword", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetPerkRank, indices: &[507], name: "GetPerkRank", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsResearchComplete, indices: &[874], name: "IsResearchComplete", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetXPForNextLevel, indices: &[533], name: "GetXPForNextLevel", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsSceneActionComplete, indices: &[550], name: "IsSceneActionComplete", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::HasLoaded3D, indices: &[555], name: "HasLoaded3D", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetReputation, indices: &[573], name: "GetReputation", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetReputationThreshold, indices: &[575], name: "GetReputationThreshold", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetVMScriptVariable, indices: &[630], name: "GetVMScriptVariable", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetVMQuestVariable, indices: &[629], name: "GetVMQuestVariable", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    // 56 = GetQuestRunning(quest). The cheap SM-vocabulary trio
// #5380 cataloged: three of the four functions the story-manager
// node corpus gates most on after the unknown-fn decline landed
// (the census: fn 79 x59 on FNV packages; 56/74/77 across Skyrim
// SM nodes).
    Row { func: ConditionFunction::GetQuestRunning, indices: &[56], name: "GetQuestRunning", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    // 74 = GetGlobalValue(global).
    Row { func: ConditionFunction::GetGlobalValue, indices: &[74], name: "GetGlobalValue", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    // 77 = GetRandomPercent() — [0, 99].
    Row { func: ConditionFunction::GetRandomPercent, indices: &[77], name: "GetRandomPercent", first_param_form_id: false, reads_run_on_entity: false, deterministic: false, reads_context: false, identity_test: false },
    // M47.2 — the location family. FO3/FNV/Oblivion author none of
// these indices (CTDA census of their masters); 610
// (LocAliasHasKeyword) is left out because FNV authors 610 as a
// different function.
    Row { func: ConditionFunction::GetInCurrentLoc, indices: &[359], name: "GetInCurrentLoc", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: true, identity_test: false },
    Row { func: ConditionFunction::GetInCurrentLocAlias, indices: &[360], name: "GetInCurrentLocAlias", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: true, identity_test: false },
    Row { func: ConditionFunction::LocationHasKeyword, indices: &[562], name: "LocationHasKeyword", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: true, identity_test: false },
    Row { func: ConditionFunction::GetKeywordDataForCurrentLocation, indices: &[651], name: "GetKeywordDataForCurrentLocation", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: true, identity_test: false },
    Row { func: ConditionFunction::GetIsEditorLocation, indices: &[565], name: "GetIsEditorLocation", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: true, identity_test: false },
    Row { func: ConditionFunction::GetIsAliasRef, indices: &[566], name: "GetIsAliasRef", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: true, identity_test: false },
    Row { func: ConditionFunction::GetIsEditorLocAlias, indices: &[567], name: "GetIsEditorLocAlias", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: true, identity_test: false },
    Row { func: ConditionFunction::LocAliasIsLocation, indices: &[605], name: "LocAliasIsLocation", first_param_form_id: false, reads_run_on_entity: false, deterministic: true, reads_context: true, identity_test: false },
    Row { func: ConditionFunction::LocationHasRefType, indices: &[563], name: "LocationHasRefType", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: true, identity_test: false },
    // 181, not its reference twin 180: Oblivion authors 180 as a
// different function.
    Row { func: ConditionFunction::HasSameEditorLocAsRefAlias, indices: &[181], name: "HasSameEditorLocAsRefAlias", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: true, identity_test: false },
    Row { func: ConditionFunction::GetEventData, indices: &[576], name: "GetEventData", first_param_form_id: false, reads_run_on_entity: false, deterministic: true, reads_context: true, identity_test: false },
    Row { func: ConditionFunction::GetLocationCleared, indices: &[250], name: "GetLocationCleared", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetKeywordDataForLocation, indices: &[606], name: "GetKeywordDataForLocation", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetLocationAliasCleared, indices: &[598], name: "GetLocationAliasCleared", first_param_form_id: false, reads_run_on_entity: false, deterministic: true, reads_context: true, identity_test: false },
    Row { func: ConditionFunction::GetKeywordDataForAlias, indices: &[608], name: "GetKeywordDataForAlias", first_param_form_id: false, reads_run_on_entity: false, deterministic: true, reads_context: true, identity_test: false },
    Row { func: ConditionFunction::IsEssential, indices: &[354], name: "IsEssential", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsProtected, indices: &[476], name: "IsProtected", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsBleedingOut, indices: &[580], name: "IsBleedingOut", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetPlayerTeammate, indices: &[453], name: "GetPlayerTeammate", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetRelationshipRank, indices: &[403], name: "GetRelationshipRank", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::HasKeyword, indices: &[560], name: "HasKeyword", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetIsGhost, indices: &[237], name: "GetIsGhost", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetIsPlayableRace, indices: &[254], name: "GetIsPlayableRace", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetPlayerInSEWorld, indices: &[], name: "GetPlayerInSEWorld", first_param_form_id: false, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    // #5750 — 426 Skyrim / FO4, 427 FO3 / FNV: the game-variant pair shape
    // `HasPerk` already has (both map to the same behaviour; each is foreign
    // in the other family, see `FOREIGN_INDICES`).
    Row { func: ConditionFunction::GetIsVoiceType, indices: &[426, 427], name: "GetIsVoiceType", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsCommandedActor, indices: &[700], name: "IsCommandedActor", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetIsSex, indices: &[70], name: "GetIsSex", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetInWorldspace, indices: &[310], name: "GetInWorldspace", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    // #6251 — the getters the ObScript VM already answers (its command id is
    // `0x1000 +` the index), catalogued so the fail-closed dialogue and
    // objective gates can read them too. Indices and parameter types from
    // xEdit `wbDefinitions{TES4,FO3,FNV,TES5,FO4,FO76,SF1}.pas`.
    Row { func: ConditionFunction::GetDisabled, indices: &[35], name: "GetDisabled", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetItemCount, indices: &[47], name: "GetItemCount", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetIsCreature, indices: &[64], name: "GetIsCreature", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetDeadCount, indices: &[84], name: "GetDeadCount", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetPCIsSex, indices: &[131], name: "GetPCIsSex", first_param_form_id: false, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsInCombat, indices: &[289], name: "IsInCombat", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetObjectiveCompleted, indices: &[420], name: "GetObjectiveCompleted", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetObjectiveDisplayed, indices: &[421], name: "GetObjectiveDisplayed", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetHealthPercentage, indices: &[431], name: "GetHealthPercentage", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetQuestCompleted, indices: &[543, 546], name: "GetQuestCompleted", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::HasSpell, indices: &[264], name: "HasSpell", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    // #6460 — the FO3 / FNV getters the ObScript VM already answers (command id `0x1000 +` the
    // index), bridged to the VM's own bodies in the evaluator (`vm_getter_command`). 365 is the
    // game-variant pair: IsChild here, `GetPlayerInSEWorld` in `OBLIVION_DIALECT`. 50, 5, 18 and 32
    // are the same functions on Oblivion and answer there too (#6554, `OBLIVION_CONDITION_GETTERS`), as
    // 286 `IsSneaking` does on every game but Fallout 76 (`condition_getter_game`).
    Row { func: ConditionFunction::IsChild, indices: &[365], name: "IsChild", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetTalkedToPC, indices: &[50], name: "GetTalkedToPC", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetHasNote, indices: &[382], name: "GetHasNote", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsWeaponSkillType, indices: &[109], name: "IsWeaponSkillType", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetWeaponAnimType, indices: &[108], name: "GetWeaponAnimType", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsInList, indices: &[372], name: "IsInList", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsWeaponInList, indices: &[399], name: "IsWeaponInList", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetVATSValue, indices: &[408], name: "GetVATSValue", first_param_form_id: false, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetVATSRightAreaFree, indices: &[518], name: "GetVATSRightAreaFree", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetVATSLeftAreaFree, indices: &[519], name: "GetVATSLeftAreaFree", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetVATSBackAreaFree, indices: &[520], name: "GetVATSBackAreaFree", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetVATSFrontAreaFree, indices: &[521], name: "GetVATSFrontAreaFree", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetVATSRightTargetVisible, indices: &[525], name: "GetVATSRightTargetVisible", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetVATSLeftTargetVisible, indices: &[526], name: "GetVATSLeftTargetVisible", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetVATSBackTargetVisible, indices: &[527], name: "GetVATSBackTargetVisible", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetVATSFrontTargetVisible, indices: &[528], name: "GetVATSFrontTargetVisible", first_param_form_id: false, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetLocked, indices: &[5], name: "GetLocked", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetCurrentTime, indices: &[18], name: "GetCurrentTime", first_param_form_id: false, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetInSameCell, indices: &[32], name: "GetInSameCell", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetBaseActorValue, indices: &[277], name: "GetBaseActorValue", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetPermanentActorValue, indices: &[495], name: "GetPermanentActorValue", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetDestructionStage, indices: &[471], name: "GetDestructionStage", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetMapMarkerVisible, indices: &[492], name: "GetMapMarkerVisible", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    // #6558 — nine more FO3 / FNV getters the VM answers, bridged the same way.
    Row { func: ConditionFunction::GetDetected, indices: &[45], name: "GetDetected", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsWeaponOut, indices: &[101], name: "IsWeaponOut", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsTorchOut, indices: &[102], name: "IsTorchOut", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetSitting, indices: &[159], name: "GetSitting", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetIsCurrentPackage, indices: &[161], name: "GetIsCurrentPackage", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::HasMagicEffect, indices: &[214], name: "HasMagicEffect", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetRestrained, indices: &[244], name: "GetRestrained", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsSneaking, indices: &[286], name: "IsSneaking", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsInInterior, indices: &[300], name: "IsInInterior", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsKiller, indices: &[409], name: "IsKiller", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    // #6545 — four more getters the VM answers, bridged the same way. `GetFriendHit` (288) and
    // `GetFactionRelation` (450) are NOT: every authored FNV condition of them carries a zero `param_1`
    // (the target the ObScript bodies need), and what the engine reads that as is not established.
    Row { func: ConditionFunction::GetCurrentAIPackage, indices: &[110], name: "GetCurrentAIPackage", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetIsReference, indices: &[136], name: "GetIsReference", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsOwner, indices: &[278], name: "IsOwner", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetHitLocation, indices: &[391], name: "GetHitLocation", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    // PERK-HOOK-007 — three more getters the VM answers, bridged the same way: the vanilla FO3 / FNV
    // *Activate* perks gate on them (`RoboticsExpert`, `MisterSandman`, `GhastlyScavenger`).
    Row { func: ConditionFunction::GetSleeping, indices: &[49], name: "GetSleeping", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetUnconscious, indices: &[242], name: "GetUnconscious", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetIsCreatureType, indices: &[438], name: "GetIsCreatureType", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    // The Oblivion dialect: these answer to no index of their own (the same
    // numbers are other functions in FO3 / FNV / Skyrim); `OBLIVION_DIALECT`
    // maps the Oblivion index to them. Indices and names from xEdit
    // `wbDefinitionsTES4.pas`.
    Row { func: ConditionFunction::GetCrimeGold, indices: &[], name: "GetCrimeGold", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::CanPayCrimeGold, indices: &[], name: "CanPayCrimeGold", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetPCFame, indices: &[], name: "GetPCFame", first_param_form_id: false, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetPCInfamy, indices: &[], name: "GetPCInfamy", first_param_form_id: false, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsGuard, indices: &[125], name: "IsGuard", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetCrime, indices: &[122], name: "GetCrime", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsTurnArrest, indices: &[], name: "IsTurnArrest", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetPCExpelled, indices: &[], name: "GetPCExpelled", first_param_form_id: true, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::IsPlayerInJail, indices: &[], name: "IsPlayerInJail", first_param_form_id: false, reads_run_on_entity: false, deterministic: true, reads_context: false, identity_test: false },
    // The Papyrus-era crime-gold family: a faction's bounty, the faction being the parameter or, with
    // none, the calling actor's crime faction. 375 / 376 / 497 are authored by Skyrim and later only;
    // 459 is `GetActorCrimePlayerEnemy` on FO3 / FNV (see `FOREIGN_INDICES`).
    Row { func: ConditionFunction::GetCrimeGoldFaction, indices: &[459], name: "GetCrimeGoldFaction", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetCrimeGoldViolent, indices: &[375], name: "GetCrimeGoldViolent", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::GetCrimeGoldNonviolent, indices: &[376], name: "GetCrimeGoldNonviolent", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    Row { func: ConditionFunction::CanPayCrimeGoldFaction, indices: &[497], name: "CanPayCrimeGoldFaction", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    // 362 is `GetPlayerHasLastRiddenHorse` on Oblivion / FO3 / FNV (see `FOREIGN_INDICES`); every later game authors it as this.
    Row { func: ConditionFunction::HasLinkedRef, indices: &[362], name: "HasLinkedRef", first_param_form_id: true, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
    // 660 is `EPTemperingItemHasKeyword` on Skyrim (see `FOREIGN_INDICES`). `param_1` is a string here (`CIS1`), not a form.
    Row { func: ConditionFunction::GetVMScriptVariableByScript, indices: &[660], name: "GetVMScriptVariableByScript", first_param_form_id: false, reads_run_on_entity: true, deterministic: true, reads_context: false, identity_test: false },
];

/// FO3 / FNV's VATS area checks (518-521) and visibility checks (525-528), which later games reuse for other
/// functions (xEdit `wbDefinitionsTES5.pas`, `wbDefinitionsFO4.pas`).
const VATS_SIDE_INDICES: [u32; 8] = [518, 519, 520, 521, 525, 526, 527, 528];

/// The CTDA indices whose meaning is Oblivion's own, with the function each
/// names there. They are the same numbers as other functions in the later
/// games (116 `GetMinorCrimeCount`, 127 `HasBeenEaten`, 249
/// `IsInDialogueWithPlayer`, 329 `IsFleeing`), so [`ROWS`] cannot hold them:
/// [`ConditionFunction::from_index_in`] consults this table first when the
/// loaded game is Oblivion.
const OBLIVION_DIALECT: &[(u32, ConditionFunction)] = &[
    (116, ConditionFunction::GetCrimeGold),
    (127, ConditionFunction::CanPayCrimeGold),
    (249, ConditionFunction::GetPCFame),
    (251, ConditionFunction::GetPCInfamy),
    (329, ConditionFunction::IsTurnArrest),
    (193, ConditionFunction::GetPCExpelled),
    (171, ConditionFunction::IsPlayerInJail),
    // 365 is `IsChild` everywhere else (#6460); Oblivion's is the Shivering Isles flag.
    (365, ConditionFunction::GetPlayerInSEWorld),
];

/// CTDA function indices that are a *different* function in some games than
/// the catalog row that owns the index, with the games where that holds
/// (#5990). xEdit's per-game definitions (`wbDefinitionsFO3.pas` /
/// `FNV.pas` / `TES5.pas` / `FO4.pas`) give:
///
/// | idx | catalogued as | is another function in |
/// |---|---|---|
/// | 403 | `GetRelationshipRank` (Skyrim/FO4) | FO3/FNV: `HasFriendDisposition` |
/// | 449 | `HasPerk` (FO3/FNV) | Skyrim, FO4: `GetFactionRelation` |
/// | 533 | `GetXPForNextLevel` (FNV) | Skyrim, FO4: `GetInfamy` |
/// | 550 | `IsSceneActionComplete` (Skyrim/FO4) | FO3/FNV: `IsGoreDisabled` |
/// | 555 | `HasLoaded3D` (Skyrim/FO4) | FO3/FNV: `GetSpellUsageNum` |
/// | 630 | `GetVMScriptVariable` (Skyrim) | FO4: `GetCombatAudioDetection` |
/// | 659 | `EPTemperingItemIsEnchanted` (Skyrim) | FO4: `HasVMScript` |
/// | 362 | `HasLinkedRef` (Skyrim and later) | Oblivion, FO3/FNV: `GetPlayerHasLastRiddenHorse` |
/// | 660 | `GetVMScriptVariableByScript` (FO4 and later) | Skyrim: `EPTemperingItemHasKeyword` |
/// | 131 | `GetPCIsSex` (Oblivion, FO3/FNV, Skyrim) | FO4, FO76, Starfield: `GetSceneActionPercent` |
/// | 426 | `GetIsVoiceType` (Skyrim/FO4) | FO3/FNV: a different function (theirs is 427) |
/// | 427 | `GetIsVoiceType` (FO3/FNV) | Skyrim, FO4: a different function (theirs is 426) |
/// | 431 | `GetHealthPercentage` (FO3/FNV) | Starfield: `GetActiveBoostDuration` |
///
/// The numeric variable slots (53 and 79) are valid only on the
/// pre-Papyrus games and have their own check in the evaluator. A game not
/// named in a row is left as it was: for every row but 131 and 431 no
/// FO76 or Starfield definition has been read, so nothing claims the index is
/// foreign there.
const FOREIGN_INDICES: &[(u32, &[GameKind])] = &[
    // `HasSpell` is Skyrim's and later; Oblivion, FO3 and FNV author 264 as `GetBarterGold`.
    (264, &[GameKind::Oblivion, GameKind::Fallout3NV]),
    // `IsWeaponInList` is FO3 / FNV's (GECK *IsWeaponInList*, index 399); Skyrim and later use 399 for `PlayIdle`,
    // and Oblivion's weapon-list test is not this evaluator's (`attacking_weapon` has no Oblivion form).
    (399, &[GameKind::Oblivion, GameKind::Skyrim, GameKind::Fallout4, GameKind::Fallout76, GameKind::Starfield]),
    // `IsWeaponSkillType` reads the skill only the FO3 / FNV and Skyrim weapon decodes carry. On Oblivion 109 is
    // `GetWeaponSkillType`, a different function with no argument.
    (109, &[GameKind::Oblivion, GameKind::Fallout4, GameKind::Fallout76, GameKind::Starfield]),
    // 108 is `GetWeaponAnimType` on FO3 / FNV; the other games' 108 is not established here.
    (108, &[GameKind::Oblivion, GameKind::Skyrim, GameKind::Fallout4, GameKind::Fallout76, GameKind::Starfield]),
    // `GetCrimeGold(faction)` is 459 on Skyrim and later; FO3 / FNV author it as `GetActorCrimePlayerEnemy`.
    (459, &[GameKind::Fallout3NV]),
    // `IsGuard` is the same function in every game, but only Oblivion, FO3 and FNV
    // author the class flag it reads; the later games' guards are not told that way.
    (125, &[GameKind::Skyrim, GameKind::Fallout4, GameKind::Fallout76, GameKind::Starfield]),
    // `IsTorchOut` is the same function in every game, but only Skyrim's hands are modelled (Hand
    // Equipment PRD §7.1); elsewhere a torch in hand is not known, so the index is not claimed.
    (102, &[GameKind::Oblivion, GameKind::Fallout3NV, GameKind::Fallout4, GameKind::Fallout76, GameKind::Starfield]),
    (403, &[GameKind::Fallout3NV]),
    (426, &[GameKind::Fallout3NV]),
    (427, &[GameKind::Skyrim, GameKind::Fallout4]),
    (449, &[GameKind::Skyrim, GameKind::Fallout4]),
    (533, &[GameKind::Skyrim, GameKind::Fallout4]),
    (550, &[GameKind::Fallout3NV]),
    (555, &[GameKind::Fallout3NV]),
    (630, &[GameKind::Fallout4]),
    // `HasLinkedRef` is Skyrim's and later (xEdit `wbDefinitionsTES5` / `FO4` / `FO76` / `SF1`); Oblivion, FO3 and FNV
    // (`wbDefinitionsTES4` / `FO3` / `FNV`) author 362 as `GetPlayerHasLastRiddenHorse`.
    (362, &[GameKind::Oblivion, GameKind::Fallout3NV]),
    // The (script, variable) `GetVMScriptVariable` is Fallout 4's, Fallout 76's and Starfield's (`wbDefinitionsFO4` /
    // `FO76` / `SF1`); Skyrim authors 660 as `EPTemperingItemHasKeyword`, and takes its variable function at 630.
    (660, &[GameKind::Skyrim]),
    // `EPTemperingItemIsEnchanted` is Skyrim's; FO4 authors 659 as `HasVMScript` (#6570).
    (659, &[GameKind::Fallout4]),
    (131, &[GameKind::Fallout4, GameKind::Fallout76, GameKind::Starfield]),
    (431, &[GameKind::Starfield]),
    // `GetPermanentActorValue` is FO3 / FNV's; Skyrim, FO4 and FO76 author 495 as `GetKillingBlowLimb`,
    // Starfield as `EPMagic_EffectIsDetrimental` (each `wbDefinitions*.pas`).
    (495, &[GameKind::Skyrim, GameKind::Fallout4, GameKind::Fallout76, GameKind::Starfield]),
    // `GetIsCreatureType` is FO3 / FNV's; Fallout 4, Fallout 76 and Starfield author 438 as `HasKey`.
    (438, &[GameKind::Fallout4, GameKind::Fallout76, GameKind::Starfield]),
    // `GetVATSValue` is FO3 / FNV's; Skyrim, Fallout 4, Fallout 76 and Starfield author 408 as `IsKiller` (each
    // `wbDefinitions*.pas`).
    (408, &[GameKind::Skyrim, GameKind::Fallout4, GameKind::Fallout76, GameKind::Starfield]),
    // `GetPerkRank` and `IsResearchComplete` are read from Starfield's definitions only, so no other game claims them.
    (507, &[GameKind::Oblivion, GameKind::Fallout3NV, GameKind::Skyrim, GameKind::Fallout4, GameKind::Fallout76]),
    (874, &[GameKind::Oblivion, GameKind::Fallout3NV, GameKind::Skyrim, GameKind::Fallout4, GameKind::Fallout76]),
];

/// Whether CTDA function `index` is a different function in `game` than the
/// catalog's row for it — the evaluator must not run the row's function there.
pub fn index_is_foreign_in(index: u32, game: GameKind) -> bool {
    FOREIGN_INDICES
        .iter()
        .any(|(foreign, games)| *foreign == index && games.contains(&game))
}

/// Whether `game` answers `HasMagicEffect` (214) from the Run-On actor's active effects, not through the ObScript
/// getter the FO3 / FNV bridge calls (`condition_getter_game`). xEdit authors 214 as `HasMagicEffect` with a
/// magic-effect parameter in Oblivion (`wbFormIDCkNoReach('Magic Effect', [MGEF])`), Skyrim and Fallout 4 (a
/// base-effect parameter), as in FO3 / FNV (each `wbDefinitions*.pas`), and the Creation Kit pages describe the same
/// test: 1 while the actor is affected by the effect, or by a spell that can apply it. The condition's parameter is
/// the effect's `MGEF` FormID, which is what an active effect stores on every game (an Oblivion `EFID` code resolves
/// to it, `cast_effect`). Fallout 4's Idiot Savant entries on *Mod Exp* (PERK-HOOK-013) test it on their own marker
/// effect, and Skyrim's `TGNightingaleShadowPerk` (`TGNightingaleShadowFFSelf`) and `PlayerWerewolfFeed` entries test it
/// too. Vanilla Oblivion (the master and its DLC plugins) authors no 214 condition, so there its consumer is a mod's.
/// Starfield authors 214 as well (`wbDefinitionsSF1.pas`) and stays Unmodelled until something there consumes it.
pub fn has_magic_effect_is_native_in(game: GameKind) -> bool {
    matches!(game, GameKind::Fallout4 | GameKind::Skyrim | GameKind::Oblivion)
}

/// Whether an authored `GetActorValue` (14) stores its `param_1` as an
/// actor-value *enum code* in `game` (#5989). Oblivion, FO3/FNV and Skyrim do
/// (xEdit `ptActorValue` = `wbActorValue` enum); only FO4 onward stores an
/// AVIF FormID, which is what the evaluator and `ActorValues` key on. Such a
/// condition is read through `condition_actor_value_form`, which translates it.
pub fn authored_actor_value_is_enum_code(game: GameKind) -> bool {
    matches!(game, GameKind::Oblivion | GameKind::Fallout3NV | GameKind::Skyrim)
}

impl ConditionFunction {
    /// Map a raw u32 function index to a typed variant. Indices
    /// outside the catalog fall through to [`Self::Unknown`].
    ///
    /// #5804 — the 49-arm `match` this used to be is a scan of [`ROWS`];
    /// the per-index commentary lives on the rows themselves.
    pub fn from_index(index: u32) -> Self {
        // Indices are the CTDA function index xEdit stores (and `parse_ctda`
        // reads from bytes 8–11) — verified against TES5Edit `wbDefinitions*.pas`
        // (FO3 == FNV for all shared functions). HasPerk is the one game-variant
        // (448 Skyrim, 449 FO3/FNV); both map to the same behaviour. Reputation
        // (573/575) is FNV-only.
        // #5431 — index 0 is deliberately unmapped: xEdit has it as
        // `GetWantBlocking` on TES5/FO4 and has no index 0 on
        // TES4/FO3/FNV, so it is not a MessageBox query. It stays
        // `Unknown` (fail-open) like every other uncatalogued function.
        match ROWS.iter().find(|row| row.indices.contains(&index)) {
            Some(row) => row.func,
            None => Self::Unknown(index),
        }
    }

    /// [`Self::from_index`] for the loaded game: Oblivion's own meanings of
    /// shared numbers ([`OBLIVION_DIALECT`]) win there, and FO3 / FNV's VATS
    /// area checks are `Unknown` in every other game; otherwise resolves as
    /// `from_index` does.
    pub fn from_index_in(game: Option<GameKind>, index: u32) -> Self {
        // xEdit: 518-521 and 525-528 are the area and visibility checks on FO3 / FNV; TES5 and later have
        // `GetVATSFrontAreaFree`, `GetLockIsBroken`, `IsPS3`, `IsWin32` on 518-521 and `GetVATSFrontTargetVisible`
        // and `IsInCriticalStage` on 525 and 528. No camera selection reads them for those games.
        if VATS_SIDE_INDICES.contains(&index) && game.is_some_and(|game| game != GameKind::Fallout3NV) {
            return Self::Unknown(index);
        }
        if game == Some(GameKind::Oblivion)
            && let Some(&(_, function)) = OBLIVION_DIALECT.iter().find(|(dialect, _)| *dialect == index) {
                return function;
            }
        Self::from_index(index)
    }

    /// Oblivion's own `(CTDA index, function)` pairs (see `OBLIVION_DIALECT`).
    #[cfg(test)]
    pub fn oblivion_dialect() -> &'static [(u32, ConditionFunction)] {
        OBLIVION_DIALECT
    }

    /// Every known (non-[`Unknown`](Self::Unknown)) function — the catalog the
    /// debug console enumerates and resolves names against.
    ///
    /// Adding a row whose games include one with a real-data leg moves that leg's
    /// declined count: re-run the `--ignored` legs of
    /// `crates/scripting/tests/condition_catalog_real_data.rs` with the change and
    /// re-pin them (the FO3 leg drifted silently three times, #7879).
    pub const CATALOG: [ConditionFunction; 126] = [
        Self::GetDistance,
        Self::GetScriptVariable,
        Self::GetQuestVariable,
        Self::GetActorValue,
        Self::GetDead,
        Self::GetStage,
        Self::GetStageDone,
        Self::GetInCell,
        Self::GetIsClass,
        Self::GetIsRace,
        Self::GetIsID,
        Self::GetFactionRank,
        Self::GetInFaction,
        Self::GetOffersServicesNow,
        Self::GetLevel,
        Self::GetEquipped,
        Self::HasPerk,
        Self::IsHardcore,
        Self::EpTemperingItemIsEnchanted,
        Self::ModdedItemHasKeyword,
        Self::GetPerkRank,
        Self::IsResearchComplete,
        Self::GetXPForNextLevel,
        Self::IsSceneActionComplete,
        Self::HasLoaded3D,
        Self::GetReputation,
        Self::GetReputationThreshold,
        Self::GetVMScriptVariable,
        Self::GetVMQuestVariable,
        Self::GetQuestRunning,
        Self::GetGlobalValue,
        Self::GetRandomPercent,
        Self::GetInCurrentLoc,
        Self::GetInCurrentLocAlias,
        Self::LocationHasKeyword,
        Self::GetKeywordDataForCurrentLocation,
        Self::GetIsEditorLocation,
        Self::GetIsAliasRef,
        Self::GetIsEditorLocAlias,
        Self::LocAliasIsLocation,
        Self::LocationHasRefType,
        Self::HasSameEditorLocAsRefAlias,
        Self::GetEventData,
        Self::GetLocationCleared,
        Self::GetKeywordDataForLocation,
        Self::GetLocationAliasCleared,
        Self::GetKeywordDataForAlias,
        Self::IsEssential,
        Self::IsProtected,
        Self::IsBleedingOut,
        Self::GetPlayerTeammate,
        Self::GetRelationshipRank,
        Self::HasKeyword,
        Self::GetIsGhost,
        Self::GetIsPlayableRace,
        Self::GetPlayerInSEWorld,
        Self::GetIsVoiceType,
        Self::IsCommandedActor,
        Self::GetIsSex,
        Self::GetInWorldspace,
        Self::GetDisabled,
        Self::GetItemCount,
        Self::GetIsCreature,
        Self::GetDeadCount,
        Self::GetPCIsSex,
        Self::IsInCombat,
        Self::GetObjectiveCompleted,
        Self::GetObjectiveDisplayed,
        Self::GetHealthPercentage,
        Self::GetQuestCompleted,
        Self::HasSpell,
        Self::IsChild,
        Self::GetTalkedToPC,
        Self::GetHasNote,
        Self::IsWeaponSkillType,
        Self::GetWeaponAnimType,
        Self::IsInList,
        Self::IsWeaponInList,
        Self::GetVATSValue,
        Self::GetVATSRightAreaFree,
        Self::GetVATSLeftAreaFree,
        Self::GetVATSBackAreaFree,
        Self::GetVATSFrontAreaFree,
        Self::GetVATSRightTargetVisible,
        Self::GetVATSLeftTargetVisible,
        Self::GetVATSBackTargetVisible,
        Self::GetVATSFrontTargetVisible,
        Self::GetLocked,
        Self::GetCurrentTime,
        Self::GetInSameCell,
        Self::GetBaseActorValue,
        Self::GetPermanentActorValue,
        Self::GetDestructionStage,
        Self::GetMapMarkerVisible,
        Self::GetDetected,
        Self::IsWeaponOut,
        Self::IsTorchOut,
        Self::GetSitting,
        Self::GetIsCurrentPackage,
        Self::HasMagicEffect,
        Self::GetRestrained,
        Self::IsSneaking,
        Self::IsInInterior,
        Self::IsKiller,
        Self::GetCurrentAIPackage,
        Self::GetIsReference,
        Self::IsOwner,
        Self::GetHitLocation,
        Self::GetSleeping,
        Self::GetUnconscious,
        Self::GetIsCreatureType,
        Self::GetCrimeGold,
        Self::CanPayCrimeGold,
        Self::GetPCFame,
        Self::GetPCInfamy,
        Self::IsGuard,
        Self::GetCrime,
        Self::IsTurnArrest,
        Self::GetPCExpelled,
        Self::IsPlayerInJail,
        Self::GetCrimeGoldFaction,
        Self::GetCrimeGoldViolent,
        Self::GetCrimeGoldNonviolent,
        Self::CanPayCrimeGoldFaction,
        Self::HasLinkedRef,
        Self::GetVMScriptVariableByScript,
    ];

    /// This function's [`ROWS`] row. `Unknown` has none — the panicking
    /// expect is the loud edge a forgotten row hits; the exhaustive walk
    /// in `tests` below is what keeps it unreachable for real variants
    /// (#5804).
    fn row(self) -> &'static Row {
        ROWS.iter()
            .find(|&row| row.func == self)
            .expect("every catalogued ConditionFunction has a ROWS entry (#5804)")
    }

    /// Whether `param_1` of this function is a FormID — the slice of catalog
    /// knowledge the plugin crate's load-order remap
    /// (`byroredux_plugin::esm::records::condition::param1_is_form_id`)
    /// mirrors by raw index. [`ROWS`] is exhaustive on purpose: adding a
    /// variant forces this decision (the ROWS walk test fails until the
    /// row exists), and `param1_form_id_table_matches_the_condition_catalog`
    /// then fails until the plugin table agrees (#5637).
    pub fn first_param_is_form_id(self) -> bool {
        !matches!(self, Self::Unknown(_)) && self.row().first_param_form_id
    }

    /// The ObScript command id (`0x1000 +` the CTDA index) of the script getter whose body answers
    /// this function, for the ones the evaluator bridges to the VM instead of re-implementing
    /// (#6460, #6558: one implementation shared by the dialogue gates and the scripts). `None` for
    /// every other function.
    pub(crate) fn vm_getter_command(self) -> Option<u16> {
        matches!(
            self,
            Self::IsChild
                | Self::GetTalkedToPC
                | Self::GetHasNote
                | Self::IsInList
                | Self::GetLocked
                | Self::GetCurrentTime
                | Self::GetInSameCell
                | Self::GetBaseActorValue
                | Self::GetDestructionStage
                | Self::GetMapMarkerVisible
                | Self::GetDetected
                | Self::IsWeaponOut
                | Self::GetSitting
                | Self::GetIsCurrentPackage
                | Self::HasMagicEffect
                | Self::GetRestrained
                | Self::IsSneaking
                | Self::IsInInterior
                | Self::IsKiller
                | Self::GetCurrentAIPackage
                | Self::GetIsReference
                | Self::IsOwner
                | Self::GetHitLocation
                | Self::GetSleeping
                | Self::GetUnconscious
                | Self::GetIsCreatureType
        )
        .then(|| 0x1000 + self.row().indices[0] as u16)
    }

    /// The canonical xEdit function name (for console listing / parsing).
    pub fn name(self) -> &'static str {
        match self {
            Self::Unknown(_) => "Unknown",
            _ => self.row().name,
        }
    }

    /// Resolve a function by its canonical name (case-insensitive). `None` for
    /// names outside [`CATALOG`](Self::CATALOG).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::CATALOG
            .iter()
            .copied()
            .find(|f| f.name().eq_ignore_ascii_case(name))
    }

    /// Whether the value depends on the entity the Run-On resolves to.
    /// `false` for functions that read only their parameters or global
    /// state — quest stages, scene progress, the Hardcore flag,
    /// `GetVMScriptVariable` (whose object is an explicit parameter) — and
    /// for every index outside the catalog, a constant 0.0.
    ///
    /// Exhaustive on purpose: [`subject_requirement`] evaluates a `false`
    /// function once on behalf of every subject, so a new variant has to
    /// carry a [`ROWS`] row rather than inherit a default.
    pub fn reads_run_on_entity(self) -> bool {
        !matches!(self, Self::Unknown(_)) && self.row().reads_run_on_entity
    }

    /// Whether the same inputs always give the same value. `false` only for
    /// `GetRandomPercent`, which draws from the Story Manager's RNG: it
    /// differs per evaluation and each evaluation advances the generator.
    ///
    /// [`subject_requirement`] must not fold such a function into "one value
    /// on behalf of every subject" — a single draw is not what each subject's
    /// own [`evaluate`] would see, so a block it decides could be wrongly
    /// emptied (or kept) for subjects that would have drawn the other way,
    /// and the pre-filter would stop being an exact superset of `evaluate`
    /// (#5645). Exhaustive on purpose, like
    /// [`reads_run_on_entity`](Self::reads_run_on_entity).
    pub fn is_deterministic(self) -> bool {
        matches!(self, Self::Unknown(_)) || self.row().deterministic
    }

    /// Whether the value depends on the [`ConditionContext`] beyond the
    /// resolved Run-On entity — the owning quest's aliases, or the location
    /// a location-alias fill tests. [`evaluate_condition`] routes these
    /// through [`evaluate_contextual`]; a context-free [`evaluate_function`]
    /// call evaluates them with an empty context.
    pub fn reads_context(self) -> bool {
        !matches!(self, Self::Unknown(_)) && self.row().reads_context
    }

    /// Whether this is an identity test: 1.0 exactly when
    /// [`Self::run_on_identity`] equals `param_1`, else 0.0.
    pub fn is_identity_test(self) -> bool {
        !matches!(self, Self::Unknown(_)) && self.row().identity_test
    }

    /// The id an identity test compares with `param_1`. `None` when the
    /// entity carries no such id (the test is then 0.0) and for every
    /// function that is not an identity test.
    pub fn run_on_identity(self, entity: EntityId, world: &World) -> Option<u32> {
        use byroredux_core::character::Background;
        match self {
            // The actor's `Background.class` / `.race`, a remapped `CLAS` /
            // `RACE` FormID. Compared in the actor's stored space —
            // identity-equal to a remapped `param_1` in single-plugin loads,
            // same contract as `GetFactionRank`.
            Self::GetIsClass => world.get::<Background>(entity).map(|b| b.class_form_id),
            Self::GetIsRace => world.get::<Background>(entity).map(|b| b.race_form_id),
            // #5041 — `GetIsID ObjectID` names the Run-On's *base object*
            // (19,344 of 19,345 `Oblivion.esm` params resolve to an `NPC_`),
            // not its placed REFR/ACHR, which is what `FormIdComponent`
            // carries. The cell loader stamps both ids on
            // `SceneAliasCandidate` (the player: base `0x7`); the base id is
            // already in the global load-order space the CTDA remap (#1666)
            // put `param_1` in, so this is a direct compare.
            Self::GetIsID => world
                .get::<crate::scene::SceneAliasCandidate>(entity)
                .map(|candidate| candidate.base_form_id)
                .filter(|&base| base != 0),
            _ => None,
        }
    }
}

/// #5804 — the six per-variant `match` blocks this file used to carry
/// (`from_index` / `name` / `first_param_is_form_id` /
/// `reads_run_on_entity` / `is_deterministic` / `reads_context` /
/// `is_identity_test`) failed to compile the moment a variant was added;
/// the [`ROWS`]-derived accessors cannot. This walk recovers that
/// guarantee.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_cover_every_variant_exactly_once_in_catalog_order() {
        // ROWS follows CATALOG's ordering — the console listing and the
        // doc-table pins depend on it.
        assert_eq!(
            ROWS.len(),
            ConditionFunction::CATALOG.len(),
            "ROWS and CATALOG disagree on the catalog's size"
        );
        for (row, catalogued) in ROWS.iter().zip(ConditionFunction::CATALOG) {
            assert_eq!(
                row.func, catalogued,
                "ROWS must list its rows in ConditionFunction::CATALOG order"
            );
        }

        // Every variant, exactly once. The `match` is what makes the walk
        // exhaustive: a new variant fails compilation here until it is
        // listed, and the count below then forces its ROWS row.
        let rows_of =
            |function: ConditionFunction| ROWS.iter().filter(|&row| row.func == function).count();
        for function in ConditionFunction::CATALOG {
            match function {
                ConditionFunction::GetVATSValue |
                ConditionFunction::GetVATSRightAreaFree |
                ConditionFunction::GetVATSLeftAreaFree |
                ConditionFunction::GetVATSBackAreaFree |
                ConditionFunction::GetVATSFrontAreaFree |
                ConditionFunction::GetVATSRightTargetVisible |
                ConditionFunction::GetVATSLeftTargetVisible |
                ConditionFunction::GetVATSBackTargetVisible |
                ConditionFunction::GetVATSFrontTargetVisible |
                ConditionFunction::GetActorValue |
                ConditionFunction::GetQuestRunning |
                ConditionFunction::GetGlobalValue |
                ConditionFunction::GetRandomPercent |
                ConditionFunction::GetDistance |
                ConditionFunction::GetDead |
                ConditionFunction::GetStage |
                ConditionFunction::GetScriptVariable |
                ConditionFunction::GetQuestVariable |
                ConditionFunction::GetStageDone |
                ConditionFunction::GetInCell |
                ConditionFunction::GetFactionRank |
                ConditionFunction::GetInFaction |
                ConditionFunction::GetOffersServicesNow |
                ConditionFunction::GetLevel |
                ConditionFunction::GetEquipped |
                ConditionFunction::GetXPForNextLevel |
                ConditionFunction::IsSceneActionComplete |
                ConditionFunction::HasLoaded3D |
                ConditionFunction::GetIsClass |
                ConditionFunction::GetIsRace |
                ConditionFunction::GetIsID |
                ConditionFunction::HasPerk |
                ConditionFunction::IsHardcore |
                ConditionFunction::EpTemperingItemIsEnchanted |
                ConditionFunction::ModdedItemHasKeyword |
                ConditionFunction::GetPerkRank |
                ConditionFunction::IsResearchComplete |
                ConditionFunction::GetReputation |
                ConditionFunction::GetReputationThreshold |
                ConditionFunction::GetVMScriptVariable |
                ConditionFunction::GetVMQuestVariable |
                ConditionFunction::GetInCurrentLoc |
                ConditionFunction::GetInCurrentLocAlias |
                ConditionFunction::LocationHasKeyword |
                ConditionFunction::GetIsEditorLocation |
                ConditionFunction::GetIsAliasRef |
                ConditionFunction::GetIsEditorLocAlias |
                ConditionFunction::LocAliasIsLocation |
                ConditionFunction::LocationHasRefType |
                ConditionFunction::HasSameEditorLocAsRefAlias |
                ConditionFunction::GetEventData |
                ConditionFunction::GetLocationCleared |
                ConditionFunction::GetLocationAliasCleared |
                ConditionFunction::GetKeywordDataForLocation |
                ConditionFunction::GetKeywordDataForAlias |
                ConditionFunction::GetKeywordDataForCurrentLocation |
                ConditionFunction::IsEssential |
                ConditionFunction::IsProtected |
                ConditionFunction::IsBleedingOut |
                ConditionFunction::GetPlayerTeammate |
                ConditionFunction::GetRelationshipRank |
                ConditionFunction::HasKeyword |
                ConditionFunction::GetIsGhost |
                ConditionFunction::GetIsPlayableRace |
                ConditionFunction::GetPlayerInSEWorld |
                ConditionFunction::GetIsVoiceType |
                ConditionFunction::IsCommandedActor |
                ConditionFunction::GetIsSex |
                ConditionFunction::GetInWorldspace |
                ConditionFunction::GetDisabled |
                ConditionFunction::GetItemCount |
                ConditionFunction::GetIsCreature |
                ConditionFunction::GetDeadCount |
                ConditionFunction::GetPCIsSex |
                ConditionFunction::IsInCombat |
                ConditionFunction::GetObjectiveCompleted |
                ConditionFunction::GetObjectiveDisplayed |
                ConditionFunction::GetHealthPercentage |
                ConditionFunction::GetQuestCompleted |
                ConditionFunction::HasSpell |
                ConditionFunction::IsChild |
                ConditionFunction::GetTalkedToPC |
                ConditionFunction::GetHasNote |
                ConditionFunction::IsWeaponSkillType |
                ConditionFunction::GetWeaponAnimType |
                ConditionFunction::IsInList |
                ConditionFunction::IsWeaponInList |
                ConditionFunction::GetLocked |
                ConditionFunction::GetCurrentTime |
                ConditionFunction::GetInSameCell |
                ConditionFunction::GetBaseActorValue |
                ConditionFunction::GetPermanentActorValue |
                ConditionFunction::GetDestructionStage |
                ConditionFunction::GetMapMarkerVisible |
                ConditionFunction::GetDetected |
                ConditionFunction::IsWeaponOut |
                ConditionFunction::IsTorchOut |
                ConditionFunction::GetSitting |
                ConditionFunction::GetIsCurrentPackage |
                ConditionFunction::HasMagicEffect |
                ConditionFunction::GetRestrained |
                ConditionFunction::IsSneaking |
                ConditionFunction::IsInInterior |
                ConditionFunction::IsKiller |
                ConditionFunction::GetCurrentAIPackage |
                ConditionFunction::GetIsReference |
                ConditionFunction::IsOwner |
                ConditionFunction::GetHitLocation |
                ConditionFunction::GetSleeping |
                ConditionFunction::GetUnconscious |
                ConditionFunction::GetIsCreatureType |
                ConditionFunction::GetCrimeGold |
                ConditionFunction::CanPayCrimeGold |
                ConditionFunction::GetPCFame |
                ConditionFunction::GetPCInfamy |
                ConditionFunction::IsGuard |
                ConditionFunction::GetCrime |
                ConditionFunction::IsTurnArrest |
                ConditionFunction::GetPCExpelled |
                ConditionFunction::IsPlayerInJail |
                ConditionFunction::GetCrimeGoldFaction |
                ConditionFunction::GetCrimeGoldViolent |
                ConditionFunction::GetCrimeGoldNonviolent |
                ConditionFunction::CanPayCrimeGoldFaction |
                ConditionFunction::HasLinkedRef |
                ConditionFunction::GetVMScriptVariableByScript => {
                    assert_eq!(
                        rows_of(function),
                        1,
                        "{} must hold exactly one ROWS row",
                        function.name()
                    );
                }
                ConditionFunction::Unknown(_) => unreachable!("CATALOG never lists Unknown"),
            }
        }
        assert_eq!(rows_of(ConditionFunction::Unknown(0)), 0);

        // Indices are unique across rows and map back to their row's
        // function; the derived accessors agree with the row's fields.
        let mut seen = std::collections::HashSet::new();
        for row in ROWS {
            assert_eq!(row.func.name(), row.name, "name() must derive from ROWS");
            assert_eq!(
                row.func.first_param_is_form_id(),
                row.first_param_form_id,
                "{}: first_param_is_form_id drifted from ROWS",
                row.name
            );
            assert_eq!(
                row.func.reads_run_on_entity(),
                row.reads_run_on_entity,
                "{}: reads_run_on_entity drifted from ROWS",
                row.name
            );
            assert_eq!(
                row.func.is_deterministic(),
                row.deterministic,
                "{}: is_deterministic drifted from ROWS",
                row.name
            );
            assert_eq!(
                row.func.reads_context(),
                row.reads_context,
                "{}: reads_context drifted from ROWS",
                row.name
            );
            assert_eq!(
                row.func.is_identity_test(),
                row.identity_test,
                "{}: is_identity_test drifted from ROWS",
                row.name
            );
            for &index in row.indices {
                assert!(seen.insert(index), "index {index} appears in two ROWS rows");
                assert_eq!(
                    ConditionFunction::from_index(index),
                    row.func,
                    "from_index({index}) must resolve to {}'s row",
                    row.name
                );
            }
        }
        // CATALOG plus the three game-variant twins: HasPerk's 448 (Skyrim),
        // GetIsVoiceType's 427 (FO3/FNV, #5750) and GetQuestCompleted's 543 (Skyrim).
        // The dialect functions have no index of their own.
        assert_eq!(seen.len(), ConditionFunction::CATALOG.len() + 3 - OBLIVION_DIALECT.len());

        // #7725 - the VATS area and visibility checks are FO3 / FNV's numbers.
        for index in VATS_SIDE_INDICES {
            assert_ne!(ConditionFunction::from_index_in(Some(GameKind::Fallout3NV), index), ConditionFunction::Unknown(index));
            for other in [GameKind::Oblivion, GameKind::Skyrim, GameKind::Fallout4, GameKind::Starfield] {
                assert_eq!(ConditionFunction::from_index_in(Some(other), index), ConditionFunction::Unknown(index));
            }
        }

        // The dialect resolves for Oblivion only, never shadows a catalogued
        // index, and every dialect function has a row.
        for &(index, function) in OBLIVION_DIALECT {
            assert_eq!(ConditionFunction::from_index_in(Some(GameKind::Oblivion), index), function);
            // 365 is the one dialect index a row shares: `IsChild` (#6460) everywhere but Oblivion.
            if index == 365 {
                assert_eq!(ConditionFunction::from_index_in(Some(GameKind::Fallout3NV), index), ConditionFunction::IsChild);
                continue;
            }
            for other in [None, Some(GameKind::Fallout3NV), Some(GameKind::Skyrim)] {
                assert_eq!(ConditionFunction::from_index_in(other, index), ConditionFunction::Unknown(index));
            }
            assert!(!seen.contains(&index), "{index} is catalogued for another function");
        }
        assert_eq!(
            ConditionFunction::from_index_in(Some(GameKind::Oblivion), 58),
            ConditionFunction::GetStage,
            "an index outside the dialect resolves as before"
        );

        // Unknown keeps its hardcoded classifications — no ROWS row.
        let unknown = ConditionFunction::Unknown(u32::MAX);
        assert_eq!(unknown.name(), "Unknown");
        assert!(!unknown.first_param_is_form_id());
        assert!(!unknown.reads_run_on_entity());
        assert!(unknown.is_deterministic());
        assert!(!unknown.reads_context());
        assert!(!unknown.is_identity_test());
        assert_eq!(ConditionFunction::from_index(u32::MAX), unknown);
    }
}
