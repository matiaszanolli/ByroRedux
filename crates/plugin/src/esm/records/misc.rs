//! Stub parsers for ~40 record types that were previously falling
//! through the `parse_esm` catch-all and getting skipped wholesale
//! (#458 / audit FO3-3-07). Each parser extracts enough data for
//! *references* into the record to resolve — typically EDID + a
//! handful of form refs + a couple of scalar fields — without doing
//! deep sub-record decoding. Full parsing of each can be tightened
//! up per-type when the consuming system lands.
//!
//! Split across themed submodules (each owns a handful of related
//! records + their regression tests):
//!
//! - [`water`] — `WATR`
//! - [`challenge`] — `CHAL`
//! - [`character`] — `HDPT` / `EYES` / `HAIR` / `CSTY` / `IDLE`
//! - [`world`] — `NAVI` / `NAVM` / `REGN` / `ECZN` / `LGTM` / `IMGS`
//!   / `ACTI` / `TERM`
//! - [`pack`] — `PACK`
//! - [`quest`] — `QUST`
//! - [`scene`] — Skyrim+ `SCEN` phase/action orchestration
//! - [`story_manager`] — Skyrim+ `SMBN` / `SMEN` / `SMQN` Story Manager
//!   quest-autostart nodes (#5366)
//! - [`dialogue`] — `DIAL` / `INFO` / `MESG`
//! - [`magic`] — `PERK` / `SPEL` / `MGEF` / `ENCH`
//! - [`effects`] — `AVIF` / `PROJ` / `EFSH` / `IMOD` / `EXPL` / `IPCT`
//!   / `IPDS` / `REPU`
//! - [`imagespace`] — animated `IMAD` lens and color-grade curves
//! - [`equipment`] — `ARMA` / `BPTD` / `COBJ` / `SLGM` /
//!   `MinimalEsmRecord`, and the `FURN` `WBDT` workbench data
//! - [`furniture`] — the Fallout 4 / Starfield `FURN` `SNAM` marker parameters (AIP-SEAT-007)
//!
//! Per-game bit layouts vary on the LGTM + DATA / HDPT / EYES / HAIR
//! records past Skyrim; the stubs parse the FO3/FNV byte layout and
//! gracefully return defaults on short buffers — Skyrim+ re-parsing
//! lands alongside the consuming system.

mod challenge;
mod character;
pub mod dialogue;
mod effects;
mod equipment;
mod furniture;
pub(crate) use equipment::parse_bptd_for_game;
mod imagespace;
mod location;
mod media_location;
mod media_set;
mod music;
pub(crate) use music::parse_named_default_music;
mod relationship;
mod magic;
pub(crate) use magic::{oblivion_effect_chain, OBLIVION_MGEF_USE_ATTRIBUTE, OBLIVION_MGEF_USE_SKILL};
pub mod pack;
mod quest;
mod recipe;
mod scene;
mod story_manager;
mod water;
mod world;

pub use challenge::{kind as challenge_kind, parse_chal, ChalRecord, FLAG_RECURRING, FLAG_SHOW_ZERO_PROGRESS, FLAG_START_DISABLED};
pub use character::{
    parse_csty, parse_eyes, parse_hair, parse_hdpt, parse_idle, parse_rads, CstyRecord, EyesRecord,
    HairRecord, HdptRecord, IdleRecord, RadiationStageRecord,
};
pub use dialogue::{
    build_conversation_tree, parse_dial, parse_dlbr, parse_info, parse_mesg, ConversationTree,
    ConversationTreeError, DialRecord, DialogueCategory, DlbrRecord, InfoDataHeader, InfoRecord, MesgRecord,
};
pub use effects::{
    parse_avif, parse_efsh, parse_expl, parse_imod, parse_ipct, parse_ipds, parse_proj, parse_repu,
    AvifRecord, EfshFill, EfshRecord, ExplRecord, ImodRecord, IpctRecord, IpdsRecord, ProjRecord, RepuRecord,
};
pub use equipment::{
    parse_arma, parse_bptd, parse_cobj, parse_minimal_esm_record, parse_rspj, parse_slgm, parse_workbench,
    ArmaRecord, BptdPart, BptdRecord, CobjRecord, MinimalEsmRecord, RspjRecord, SlgmRecord, WorkbenchData,
    DEFAULT_BODY_PART_DATA, PLAYER_BODY_PART_DATA,
};
pub use furniture::{
    authors_furniture_markers, furniture_marker_kind, parse_furniture_markers, sleep_surface, FurnitureMarkerParams,
    FurnitureMarkers, BED_KEYWORDS, FLOOR_BED_KEYWORDS, LEAN_KEYWORDS, MNAM_IS_SLEEP_FURNITURE, SIT_KEYWORDS,
};
pub use imagespace::{parse_imad, ImadColorKey, ImadRecord, ImadScalarKey};
pub use location::{carried as lctn_carried, parse_lctn, LctnRecord, LctnRefTables};
pub use media_location::{parse_aloc, FactionNotFound, LoopingOption, MediaLocationRecord};
pub use media_set::{parse_mset, IncidentalMediaSet, MediaSetKind, MediaSetRecord};
pub use music::{
    first_playable_track, parse_default_music, parse_default_meltdown_explosion, parse_musc, parse_must, DefaultMusic, MuscRecord, MustKind, MustLoop,
    MustRecord, MUSC_ABRUPT_TRANSITION, MUSC_CYCLE_TRACKS, MUSC_DUCKS_CURRENT_TRACK,
    MUSC_MAINTAIN_TRACK_ORDER, MUSC_PLAYS_ONE_SELECTION,
};
pub use recipe::{parse_rcct, parse_rcpe, RcctRecord, RcpeRecord};
pub use relationship::{parse_rela, RelaRecord};
pub use magic::{
    parse_ench, parse_mgef, parse_mgef_for_game, parse_perk, parse_spel, ActorValueRef, EnchRecord,
    MagicArchetype, MagicEffectItem, MgefRecord, PerkConditionTab, PerkEntry, PerkEntryBody, PerkEntryDetails,
    PerkFunctionData, PerkRecord, SpelRecord, SpellType,
    MGEF_FLAG_DETRIMENTAL, MGEF_FLAG_RECOVER,
};
pub use pack::{
    parse_pack, parse_pack_versioned, ForceGreetLine, PackDataInput, PackDataTarget,
    PackDataTargetKind, PackClock, PackDataValue, PackDays, PackLocation, PackLocationTarget, PackMonth, PackObjectClass,
    PackProcedure, PackRecord, PackSeason, ZERO_DURATION_DECLINE, PackSchedule, PackTarget, PackTargetKind, PackTopicData, PKDT_INTERRUPT_RANDOM_CONVERSATIONS,
};
pub use quest::{
    parse_qust, AliasFillType, AliasFlags, AliasInjectedData, AliasLinkedAlias, QuestAlias,
    QuestObjective, QuestObjectiveTarget, QuestObjectiveTargetKind, QuestStage, QuestStageLogEntry,
    QustRecord, ALIAS_FLAG_ACTORS_ONLY, ALIAS_FLAG_ALLOW_CLEARED, ALIAS_FLAG_ALLOW_DEAD,
    ALIAS_FLAG_ALLOW_DESTROYED, ALIAS_FLAG_ALLOW_DISABLED, ALIAS_FLAG_ALLOW_RESERVED,
    ALIAS_FLAG_ALLOW_REUSE, ALIAS_FLAG_APPLY_TO_NON_ALIASED_REFS,
    ALIAS_FLAG_CLEAR_NAMES_WHEN_REMOVED, ALIAS_FLAG_CLOSEST, ALIAS_FLAG_COMPANION,
    ALIAS_FLAG_CREATE_TEMPORARY, ALIAS_FLAG_ESSENTIAL, ALIAS_FLAG_EXTERNAL_LINKED,
    ALIAS_FLAG_FORCED_BY_ALIASES, ALIAS_FLAG_INITIALLY_DISABLED, ALIAS_FLAG_IN_LOADED_AREA,
    ALIAS_FLAG_NO_PICKPOCKET, ALIAS_FLAG_OPTIONAL, ALIAS_FLAG_OPTIONAL_ALL_SCENES,
    ALIAS_FLAG_PROTECTED, ALIAS_FLAG_QUEST_OBJECT, ALIAS_FLAG_RESERVES, ALIAS_FLAG_STORES_TEXT,
    ALIAS_FLAG_USES_STORED_TEXT, QUEST_FLAG_ACTIVE, QUEST_FLAG_ALLOW_REPEATED_STAGES,
    QUEST_FLAG_COMPLETED, QUEST_FLAG_FAILED, QUEST_FLAG_RUN_ONCE,
    QUEST_FLAG_START_GAME_ENABLED, QUEST_LOG_FLAG_COMPLETE_QUEST, QUEST_LOG_FLAG_FAIL_QUEST,
    QUEST_STAGE_FLAG_SHUT_DOWN, QUEST_STAGE_FLAG_START_UP,
};
pub use scene::{
    parse_scen, ScenRecord, SceneAction, SceneActionType, SceneActor, ScenePhase,
    SCENE_BEGIN_ON_QUEST_START, SCENE_INTERRUPTIBLE, SCENE_REPEAT_CONDITIONS, SCENE_SHOW_ALL_TEXT,
    SCENE_STOP_QUEST_ON_END,
};
pub use story_manager::{
    parse_sm_node, SmNodeKind, SmNodePolicies, SmNodeRecord, SmQuestLink, SM_DNAM_NUM_QUESTS_TO_RUN,
};
pub use water::{parse_watr, WaterParams, WatrRecord};
pub use world::{
    parse_acti, parse_cndf, parse_equp, parse_kywd, slot_hands, SlotHands, parse_aoru, parse_eczn, parse_imgs, parse_lgtm, parse_navi, parse_navm, parse_navm_for_index, parse_regn, parse_term,
    select_active_region_sound, ActiRecord, AttractionRuleRecord, CndfRecord, EqupRecord, KywdRecord, EcznRecord, ImgsRecord, LgtmRecord, NaviRecord,
    NavmExternalConnection, NavmRecord, NavmTriangle, RegionArea, RegionDataEntry, RegionDataKind,
    RegionDataPayload, RegionSound, RegionWeather, RegnRecord, HackDifficulty, TermRecord,
};
