//! Profile-specific inventories of Scaleform calls made into the game host.

use crate::ScaleformProfile;

/// How a menu expects a host method to complete.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScaleformHostMethodKind {
    /// The menu does not pass a `GameDelegate` response callback.
    Command,
    /// The menu passes a callback and expects the host to invoke `respond`.
    Request,
}

/// Confidence behind a catalog entry's [`ScaleformHostMethodKind`]
/// classification. #3773 — the FO4 catalog's 269 entries mix two different
/// provenances with no marker distinguishing them: `unanswered_methods()`
/// consumers (whoever lands a handler against this catalog) previously had
/// no way to tell a `kind` read directly from source or protocol from one a
/// name-prefix heuristic guessed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScaleformKindProvenance {
    /// `kind` reflects a measured fact. All 143 Skyrim entries carry it, in
    /// three evidence classes (see [`SKYRIM_SKYUI_METHODS`]'s own doc): the 74
    /// SkyUI-sourced entries follow the AVM1 GameDelegate protocol from
    /// SkyUI's own source (the fourth-argument rule; 62 commands, 12
    /// requests), and the 68 #3103 corpus-sweep entries carry a measured
    /// per-site arity (#4721's scanner records every `CallMethod` argument
    /// count) which the same rule types — four arguments ⇔ `Request`, the
    /// two-argument complement ⇔ `Command` (64 commands, 4 requests:
    /// `LoadDLC` and `RequestLoadingText` by #4720, `GetMouseButtonForSetDestination`
    /// and `ShouldShowMod` by #5274; the corpus has no mixed-arity name), and one Skyrim LE call SE lacks
    /// (`ToggleFavorite`, a two-argument command, #6826). The FO4
    /// catalog's original 138 F4CF-reconstructed entries had `kind` read
    /// from reconstructed ActionScript source, not inferred from the name.
    Measured,
    /// `kind` was inferred from a `Get*`/`Is*`/`Should*`/`Can*`/`get*`
    /// name-prefix heuristic — the 131 entries #2966's corpus sweep added
    /// to the FO4 catalog, whose sweep was name-only (no per-site arity
    /// was recorded, so no rule can type them). The heuristic's boundary
    /// is demonstrably imprecise (#3773): every `Request`-classified entry
    /// happens to match the prefix set (none was ever promoted to
    /// `Request` against evidence that contradicted the rule), while at
    /// least 16 `Command`-classified FO4 names carry query-shaped verbs
    /// (`Request*`, `Check*`, `Validate*`, …) the prefix set doesn't cover
    /// at all — so a `Command` here is a weaker claim than a `Measured`
    /// one. No Skyrim entry carries this provenance any more (#5274).
    HeuristicNamePrefix,
}

/// One method in a profile's known host surface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScaleformHostMethod {
    pub name: &'static str,
    pub kind: ScaleformHostMethodKind,
    pub provenance: ScaleformKindProvenance,
}

/// Native object installed by a profile on the root ActionScript object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScaleformHostObject {
    /// Dynamic property containing the native function table.
    pub property: &'static str,
    /// Root callback invoked after the function table is populated.
    pub on_create: &'static str,
    /// Root callback invoked before the native object is released.
    pub on_destroy: &'static str,
}

impl ScaleformHostMethod {
    const fn command(name: &'static str) -> Self {
        Self {
            name,
            kind: ScaleformHostMethodKind::Command,
            provenance: ScaleformKindProvenance::Measured,
        }
    }

    const fn request(name: &'static str) -> Self {
        Self {
            name,
            kind: ScaleformHostMethodKind::Request,
            provenance: ScaleformKindProvenance::Measured,
        }
    }

    /// #3773 — sibling of [`Self::command`] for one of the corpus-sweep
    /// entries typed by the name-prefix heuristic. FO4-only: #2966's 131
    /// entries (no Skyrim entry has used it since #5274; see
    /// [`ScaleformKindProvenance::HeuristicNamePrefix`]).
    const fn command_heuristic(name: &'static str) -> Self {
        Self {
            name,
            kind: ScaleformHostMethodKind::Command,
            provenance: ScaleformKindProvenance::HeuristicNamePrefix,
        }
    }

    /// #3773 — sibling of [`Self::request`] for one of the corpus-sweep
    /// entries typed by the name-prefix heuristic. FO4-only: #2966's 131
    /// entries (no Skyrim entry has used it since #5274; see
    /// [`ScaleformKindProvenance::HeuristicNamePrefix`]).
    const fn request_heuristic(name: &'static str) -> Self {
        Self {
            name,
            kind: ScaleformHostMethodKind::Request,
            provenance: ScaleformKindProvenance::HeuristicNamePrefix,
        }
    }
}

/// Read-only host-method catalog selected by the active runtime profile.
#[derive(Clone, Copy, Debug)]
pub struct ScaleformHostCatalog {
    profile: ScaleformProfile,
}

impl ScaleformHostCatalog {
    pub const fn for_profile(profile: ScaleformProfile) -> Self {
        Self { profile }
    }

    pub const fn profile(self) -> ScaleformProfile {
        self.profile
    }

    pub fn methods(self) -> &'static [ScaleformHostMethod] {
        match self.profile {
            ScaleformProfile::SkyrimAvm1 => SKYRIM_SKYUI_METHODS,
            ScaleformProfile::Fallout4Avm2 => FALLOUT4_BGS_CODE_OBJECT_METHODS,
        }
    }

    pub const fn host_object(self) -> Option<ScaleformHostObject> {
        match self.profile {
            ScaleformProfile::SkyrimAvm1 => None,
            ScaleformProfile::Fallout4Avm2 => Some(ScaleformHostObject {
                property: "BGSCodeObj",
                on_create: "onCodeObjCreate",
                on_destroy: "onCodeObjDestruction",
            }),
        }
    }

    pub fn find(self, name: &str) -> Option<&'static ScaleformHostMethod> {
        self.methods()
            .binary_search_by(|method| method.name.cmp(name))
            .ok()
            .map(|index| &self.methods()[index])
    }

    /// The Phase 0 behaviour class of a catalog method (M48 GUI-HOST-001): its target class,
    /// the H2 reason and the canonical API (see [`crate::behaviour`]). `None` for a method the
    /// catalog lacks (H4).
    pub fn behaviour(self, name: &str) -> Option<&'static crate::HostBehaviour> {
        self.find(name).and_then(|_| crate::behaviour::behaviour(self.profile, name))
    }

    pub fn contains(self, name: &str) -> bool {
        self.find(name).is_some()
    }

    pub fn is_empty(self) -> bool {
        self.methods().is_empty()
    }

    pub fn len(self) -> usize {
        self.methods().len()
    }
}

// Literal GameDelegate.call sites in SkyUI's Skyrim interface sources, pinned
// to tree 835428728e2305865e220fdfc99d791434955eb1. Entries with a fourth
// callback argument are requests; the remainder are commands.
//
// Source: https://github.com/schlangster/skyui/tree/master/src
//
// #3103 — now *measured* against the shipped corpus, not only read off that
// snapshot. `avm1_host::tests::installed_skyrim_host_calls_are_all_cataloged`
// walks every `GameDelegate.call` site in all 53 movies of `Skyrim -
// Interface.bsa`: 141 distinct host methods across 35 movies, of which **68
// are missing from this table** and exactly 1 entry here (`SliderClose`) is
// never called by a vanilla menu. A further 72 call sites pass a runtime name
// (`this.callbackName` and friends) that no static walk can resolve.
//
// So this table *was* close to a subset of what the game actually calls, which
// is the expected shape for a SkyUI-sourced list — SkyUI replaces these menus.
//
// #3103, regeneration half — those 68 are now merged in, bringing this array
// to 142 (the 141 the sweep found plus `SliderClose`). #4720 closed the
// gap this paragraph used to record: the sweep's scanner records each
// site's `CallMethod` argument count, and SkyUI's "a fourth argument means
// the call expects a response" rule transfers after all — the corpus
// resolves 16 four-argument request methods and 125 two-argument command
// methods, with no name ever at a mixed arity (the sweep test asserts
// exactly that). The rule is pinned by the corpus sweep test ("four-arg ⇔
// Request", every cataloged entry). #5274 — the arity measurement covers
// the whole sweep set, not just the two names #4720 promoted: all 68
// entries are `Measured` now (`LoadDLC` / `RequestLoadingText` by their
// four-argument sites, the other 66 — including
// `GetMouseButtonForSetDestination` and `ShouldShowMod` — by the same
// rule over their own measured sites: four arguments ⇔ `Request`, the
// two-argument complement ⇔ `Command`). No Skyrim entry keeps the
// name-prefix heuristic.
//
// Landing a guess here is sound for the same reason it was for Fallout 4, and
// the reason is worth restating because it is what makes the difference
// between a guess and a lie: `kind` selects a *diagnostic bucket only*.
// `host.rs::record_call` queues every call onto `state.calls` whatever its
// dispatch, and computes the return value from the configured response
// regardless of `kind`. A misclassified entry therefore moves a name between
// `unanswered_methods()` and a plain `Queued`; it cannot drop a call, stall a
// menu or change a returned value. What it *does* buy is that these 68 names
// stop arriving as `unknown_methods()` — a bucket that should mean "this build
// has never heard of this method", not "we measured it and can't type it".
//
// A fourth-argument call site appearing in some future corpus (a SkyUI install,
// a DLC archive) is more measured evidence for an entry already `Measured`
// since #5274; a site that disagrees with the entry's kind is a
// fourth-argument-rule counterexample and wants the corpus sweep test to fail
// loudly.
static SKYRIM_SKYUI_METHODS: &[ScaleformHostMethod] = &[
    ScaleformHostMethod::command("ActivateJoyConStrapInstruction"),
    ScaleformHostMethod::command("AuxButtonPress"),
    ScaleformHostMethod::command("CONTINUE"),
    ScaleformHostMethod::request("CalculateCharge"),
    ScaleformHostMethod::request("CanFadeItemInfo"),
    ScaleformHostMethod::command("Cancel"),
    ScaleformHostMethod::command("ChangeDoubleMorph"),
    ScaleformHostMethod::command("ChangeFaceDetails"),
    ScaleformHostMethod::command("ChangeHairColorPreset"),
    ScaleformHostMethod::command("ChangeHeadPart"),
    ScaleformHostMethod::command("ChangeHeadPreset"),
    ScaleformHostMethod::command("ChangeName"),
    ScaleformHostMethod::command("ChangePreset"),
    ScaleformHostMethod::command("ChangeRace"),
    ScaleformHostMethod::command("ChangeTintingMask"),
    ScaleformHostMethod::command("ChangeUser"),
    ScaleformHostMethod::command("ChangeWeight"),
    ScaleformHostMethod::command("CharacterSelected"),
    ScaleformHostMethod::request("CheckForMouseEquip"),
    ScaleformHostMethod::command("ChooseItem"),
    ScaleformHostMethod::command("ClickCallback"),
    ScaleformHostMethod::command("CloseMenu"),
    ScaleformHostMethod::command("CloseTweenMenu"),
    ScaleformHostMethod::command("ConfirmDone"),
    ScaleformHostMethod::command("CraftButtonPress"),
    ScaleformHostMethod::command("CraftSelectedItem"),
    ScaleformHostMethod::command("CreationClub"),
    ScaleformHostMethod::command("CurrentLocationCallback"),
    ScaleformHostMethod::command("DeleteSave"),
    ScaleformHostMethod::command("DisabledItemSelect"),
    ScaleformHostMethod::command("DoDeleteSaveUISanityCheck"),
    ScaleformHostMethod::command("DoLoadDLCPlugins"),
    ScaleformHostMethod::command("DownloadAll"),
    ScaleformHostMethod::command("EndItemRename"),
    ScaleformHostMethod::command("EndPressStartState"),
    ScaleformHostMethod::command("EquipItem"),
    ScaleformHostMethod::command("ExecuteCommand"),
    ScaleformHostMethod::command("Exit"),
    ScaleformHostMethod::command("FadeDone"),
    ScaleformHostMethod::command("FirstTimeOunceDataTransferCheck"),
    ScaleformHostMethod::command("ForceStopSaveListLoading"),
    ScaleformHostMethod::request("GetButtonFromUserEvent"),
    ScaleformHostMethod::request("GetMouseButtonForSetDestination"),
    ScaleformHostMethod::request("GetRawDealWarningString"),
    ScaleformHostMethod::command("HELP"),
    ScaleformHostMethod::command("HideComplete"),
    ScaleformHostMethod::command("HighlightMenu"),
    ScaleformHostMethod::command("IsOKtoLoad"),
    ScaleformHostMethod::command("ItemCardListCallback"),
    ScaleformHostMethod::command("ItemDrop"),
    ScaleformHostMethod::command("ItemSelect"),
    ScaleformHostMethod::command("ItemTransfer"),
    ScaleformHostMethod::command("LOAD"),
    // #4720 — the corpus sweep measured its one call site passing four
    // arguments (scope + response callback), which is SkyUI's own
    // fourth-argument rule typing it Request. Promoted from #3773's
    // name-prefix `Command` exactly as the array doc prescribes.
    ScaleformHostMethod::request("LoadDLC"),
    ScaleformHostMethod::command("LoadGame"),
    ScaleformHostMethod::command("MOD"),
    ScaleformHostMethod::command("MarkerClick"),
    ScaleformHostMethod::command("ModManager"),
    ScaleformHostMethod::command("MoveCamera"),
    ScaleformHostMethod::command("NEW"),
    ScaleformHostMethod::command("OK"),
    ScaleformHostMethod::command("ORBISDeleteSave"),
    ScaleformHostMethod::command("OnDisabledLoadPress"),
    ScaleformHostMethod::command("OnOunceDataTransfer"),
    ScaleformHostMethod::command("OnPS5DataTransfer"),
    ScaleformHostMethod::command("OpenAnimFinished"),
    ScaleformHostMethod::command("OpenHighlightedMenu"),
    ScaleformHostMethod::command("OpenJournalCallback"),
    ScaleformHostMethod::command("OpenKinectTuner"),
    ScaleformHostMethod::command("OpenMarketplace"),
    ScaleformHostMethod::command("OptionChange"),
    ScaleformHostMethod::command("PlaySound"),
    ScaleformHostMethod::command("PopulateCharacterList"),
    ScaleformHostMethod::command("PopulateCreationClubTopics"),
    ScaleformHostMethod::command("PopulateHelpTopics"),
    ScaleformHostMethod::command("PrepSaveGameScreenshot"),
    ScaleformHostMethod::command("QuantitySliderOpen"),
    ScaleformHostMethod::command("QuickSave"),
    ScaleformHostMethod::command("QuitToDesktop"),
    ScaleformHostMethod::command("QuitToMainMenu"),
    ScaleformHostMethod::command("RegisterHUDComponents"),
    ScaleformHostMethod::command("RememberCurrentTabIndex"),
    ScaleformHostMethod::command("RequestAudioOptions"),
    ScaleformHostMethod::command("RequestCreationClubText"),
    ScaleformHostMethod::command("RequestDisplayOptions"),
    ScaleformHostMethod::command("RequestGameplayOptions"),
    ScaleformHostMethod::command("RequestHelpText"),
    ScaleformHostMethod::command("RequestInputMappings"),
    ScaleformHostMethod::request("RequestIsOnPC"),
    ScaleformHostMethod::request("RequestItemCardInfo"),
    // #4720 — measured four-argument call site (response callback);
    // see `LoadDLC` above.
    ScaleformHostMethod::request("RequestLoadingText"),
    ScaleformHostMethod::command("RequestObjectivesData"),
    ScaleformHostMethod::request("RequestPlayerInfo"),
    ScaleformHostMethod::request("RequestQuestsData"),
    ScaleformHostMethod::command("ResetControlsToDefaults"),
    ScaleformHostMethod::command("ResetControlsToDefaults_Ounce"),
    ScaleformHostMethod::command("SAVE"),
    ScaleformHostMethod::command("SaveControls"),
    ScaleformHostMethod::command("SaveGame"),
    ScaleformHostMethod::command("SaveIndices"),
    ScaleformHostMethod::command("SaveSettings"),
    ScaleformHostMethod::command("SetAllowTextInput"),
    ScaleformHostMethod::command("SetFadedIn"),
    ScaleformHostMethod::command("SetLocalMapExtents"),
    ScaleformHostMethod::command("SetSaveDisabled"),
    ScaleformHostMethod::command("SetSelectedCategory"),
    ScaleformHostMethod::command("SetSelectedItem"),
    ScaleformHostMethod::command("SetVersionText"),
    ScaleformHostMethod::request("ShouldShowKinectTunerOption"),
    ScaleformHostMethod::request("ShouldShowMod"),
    ScaleformHostMethod::command("ShowItem3D"),
    ScaleformHostMethod::command("ShowShoutFail"),
    ScaleformHostMethod::command("ShowSoulGemList"),
    ScaleformHostMethod::command("ShowTargetOnMap"),
    ScaleformHostMethod::command("ShowTweenMenu"),
    ScaleformHostMethod::command("ShowVirtualKeyboard"),
    ScaleformHostMethod::command("SkipText"),
    ScaleformHostMethod::command("Sky10DLCPressed"),
    ScaleformHostMethod::command("SliderClose"),
    ScaleformHostMethod::command("StartCloseMenu"),
    ScaleformHostMethod::command("StartMouseRotation"),
    ScaleformHostMethod::command("StartRemapMode"),
    ScaleformHostMethod::command("StartState"),
    ScaleformHostMethod::command("StopMouseRotation"),
    ScaleformHostMethod::command("TakeAllItems"),
    ScaleformHostMethod::command("ToggleFavorite"),
    ScaleformHostMethod::command("ToggleMapCallback"),
    ScaleformHostMethod::request("ToggleQuestActiveStatus"),
    ScaleformHostMethod::command("ToggleShowMiscObjectives"),
    ScaleformHostMethod::command("TopicClicked"),
    ScaleformHostMethod::command("Train"),
    ScaleformHostMethod::command("UpdateItem3D"),
    ScaleformHostMethod::command("UseCurrentCharacterFilter"),
    ScaleformHostMethod::command("ZoomItemModel"),
    ScaleformHostMethod::command("ZoomPC"),
    ScaleformHostMethod::command("addHealth"),
    ScaleformHostMethod::command("addMagicka"),
    ScaleformHostMethod::command("addStamina"),
    ScaleformHostMethod::command("buttonPress"),
    ScaleformHostMethod::command("currentState"),
    ScaleformHostMethod::command("fadeOutStarted"),
    ScaleformHostMethod::command("myLog"),
    ScaleformHostMethod::request("updateStats"),
];

// #2966 — regenerated from `installed_fallout4_host_calls_are_all_forwarded`'s
// corpus sweep against `Fallout4 - Interface.ba2` (311 movies, 2026-08-19),
// not just from F4CF/Interface's reconstructed sources. That sweep measures
// BOTH directions: every `BGSCodeObj.<method>` call site actually shipped
// across the whole archive, and which catalog entries nothing in it calls.
//
// The array below is the union: the original 138 F4CF-reconstructed entries
// plus the 131 real call sites the sweep found outside them — 269 total,
// covering the corpus this repo can measure. `kind` is classified by name
// prefix (`Get*` / `Is*` / `Should*` / `Can*` / `get*`, camelCase-boundary
// matched so `Cancel`/`CancelPlayback` don't false-positive on `Can*`) as a
// first pass per #2966's suggested fix — BGSCodeObj has no GameDelegate-style
// callback protocol, so `Request` here means "the sweep's own inventory + a
// naming convention marks this a query", not "this movie passed a response
// callback"; getting it wrong only misroutes a diagnostic bucket
// (`unanswered_methods()`), never the actual `ExternalInterface` return value
// (see `host.rs::record_call` — `dispatch` is bookkeeping, `return_value` is
// computed from the configured response regardless of `kind`).
//
// 45 of the original 138 are unreferenced by this one archive. Kept, not
// deleted: this sweep only covers the base-game interface archive, and FO4
// ships additional Scaleform-driving DLC (Far Harbor, Nuka-World, Vault-Tec
// Workshop, Automatron, Contraptions/Wasteland/Vault-Tec DLC) and
// Creation-Club content in their own archives this repo doesn't have on disk
// to sweep — an unreferenced-here entry is not evidence it's unused by any
// shipped Fallout 4 content.
//
// Source: https://github.com/F4CF/Interface/tree/master/Data/Interface/Source/Bethesda
static FALLOUT4_BGS_CODE_OBJECT_METHODS: &[ScaleformHostMethod] = &[
    ScaleformHostMethod::command_heuristic("Accept"),
    ScaleformHostMethod::command("ActivateScrollSound"),
    ScaleformHostMethod::command_heuristic("AreModsLoaded"),
    ScaleformHostMethod::command("BackLevel"),
    ScaleformHostMethod::command_heuristic("CClubBlockedByBnet"),
    ScaleformHostMethod::command_heuristic("CClubBlockedByPermissions"),
    ScaleformHostMethod::request("CanRepairSelectedItem"),
    ScaleformHostMethod::command_heuristic("Cancel"),
    ScaleformHostMethod::command_heuristic("CancelPlayback"),
    ScaleformHostMethod::command("CenterMarkerRequest"),
    ScaleformHostMethod::command_heuristic("ChangeBeard"),
    ScaleformHostMethod::command_heuristic("ChangeCharacterPreset"),
    ScaleformHostMethod::command_heuristic("ChangeColor"),
    ScaleformHostMethod::command_heuristic("ChangeHairColor"),
    ScaleformHostMethod::command_heuristic("ChangeHairStyle"),
    ScaleformHostMethod::command_heuristic("ChangePreset"),
    ScaleformHostMethod::command_heuristic("ChangePresetIntensity"),
    ScaleformHostMethod::command_heuristic("ChangeSex"),
    ScaleformHostMethod::command("CheckHardcoreModeFastTravel"),
    ScaleformHostMethod::command("CheckRequirements"),
    ScaleformHostMethod::command_heuristic("ClearBoneRegionTint"),
    ScaleformHostMethod::command_heuristic("ClearDetails"),
    ScaleformHostMethod::command_heuristic("ClearPickData"),
    ScaleformHostMethod::command("ClearPlayerMarker"),
    ScaleformHostMethod::command_heuristic("ClearTemporaryDetail"),
    ScaleformHostMethod::command("CloseMenu"),
    ScaleformHostMethod::command_heuristic("ConfirmAndCloseMenu"),
    ScaleformHostMethod::command("ConfirmBuild"),
    ScaleformHostMethod::command_heuristic("ContinueGame"),
    ScaleformHostMethod::command_heuristic("CreateSavePoint"),
    ScaleformHostMethod::command_heuristic("CreateUndoPoint"),
    ScaleformHostMethod::command_heuristic("CycleBodyPart"),
    ScaleformHostMethod::command_heuristic("CycleTarget"),
    ScaleformHostMethod::command_heuristic("DeleteDLC"),
    ScaleformHostMethod::command_heuristic("DeleteSave"),
    ScaleformHostMethod::command_heuristic("DoQuicksave"),
    ScaleformHostMethod::command_heuristic("DownloadAll"),
    ScaleformHostMethod::command_heuristic("DownloadCreation"),
    ScaleformHostMethod::command_heuristic("EndBodyEdit"),
    ScaleformHostMethod::command("EndRotate3DItem"),
    ScaleformHostMethod::command_heuristic("EnterCreationClub"),
    ScaleformHostMethod::command_heuristic("EnterCreditsScreen"),
    ScaleformHostMethod::command_heuristic("EnterCreditsScreenFromExpandedMenu"),
    ScaleformHostMethod::command_heuristic("EnterDetailsScreen"),
    ScaleformHostMethod::command("ExamineItem"),
    ScaleformHostMethod::command_heuristic("ExecuteCritical"),
    ScaleformHostMethod::command("FastTravel"),
    ScaleformHostMethod::command("FillModPartArray"),
    ScaleformHostMethod::command_heuristic("FinishLoadGame"),
    ScaleformHostMethod::command_heuristic("FinishSaveGame"),
    ScaleformHostMethod::request("GetButtonFromUserEvent"),
    ScaleformHostMethod::request_heuristic("GetDetailColor"),
    ScaleformHostMethod::request_heuristic("GetDetailColorCount"),
    ScaleformHostMethod::request_heuristic("GetDetailIntensity"),
    ScaleformHostMethod::request("GetDisplayRate"),
    ScaleformHostMethod::request_heuristic("GetExtraGroupName"),
    ScaleformHostMethod::request_heuristic("GetFeatureData"),
    ScaleformHostMethod::request("GetHackingBoardCharHeight"),
    ScaleformHostMethod::request("GetHackingBoardCharWidth"),
    ScaleformHostMethod::request_heuristic("GetHasDetailsApplied"),
    ScaleformHostMethod::request_heuristic("GetHasInstalledContent"),
    ScaleformHostMethod::request_heuristic("GetHasSavedGames"),
    ScaleformHostMethod::request_heuristic("GetLastCharacterPreset"),
    ScaleformHostMethod::request("GetNumGuesses"),
    ScaleformHostMethod::request("GetPerkInfoByRank"),
    ScaleformHostMethod::request_heuristic("GetShowBethesdaNetOption"),
    ScaleformHostMethod::request_heuristic("GetShowCreationClubOption"),
    ScaleformHostMethod::request("GetStartingListPosition"),
    ScaleformHostMethod::request("GetXPInfo"),
    ScaleformHostMethod::command("HideMenu"),
    ScaleformHostMethod::command_heuristic("HighlightBoneRegion"),
    ScaleformHostMethod::command("HolotapeActivate"),
    ScaleformHostMethod::command_heuristic("InitCreationClub"),
    ScaleformHostMethod::command_heuristic("InitLoginObject"),
    ScaleformHostMethod::command_heuristic("InitialPopulateLoadList"),
    ScaleformHostMethod::request_heuristic("IsDLCReady"),
    ScaleformHostMethod::request_heuristic("IsMainMenuReady"),
    ScaleformHostMethod::request("IsSelectedItemEquipped"),
    ScaleformHostMethod::command("ItemDrop"),
    ScaleformHostMethod::command("ItemSelect"),
    ScaleformHostMethod::command_heuristic("Land"),
    ScaleformHostMethod::command_heuristic("ModsBlockedByBnet"),
    ScaleformHostMethod::command_heuristic("NotifyForWittyBanter"),
    ScaleformHostMethod::command("OnAcceptPress"),
    ScaleformHostMethod::command("OnAlternateButton"),
    ScaleformHostMethod::command_heuristic("OnAnimateOutComplete"),
    ScaleformHostMethod::command("OnBuildFailed"),
    ScaleformHostMethod::command("OnMenuItemSelect"),
    ScaleformHostMethod::command("OnMobileSettingsLoaded"),
    ScaleformHostMethod::command_heuristic("OnPS5DataTransfer"),
    ScaleformHostMethod::command("OnScrollingStarted"),
    ScaleformHostMethod::command("OnScrollingStopped"),
    ScaleformHostMethod::command("OnSpeechChallengeAnimComplete"),
    ScaleformHostMethod::command_heuristic("PlayCancelSound"),
    ScaleformHostMethod::command("PlayFocusSound"),
    ScaleformHostMethod::command_heuristic("PlayOKSound"),
    ScaleformHostMethod::command("PlayPerkSound"),
    ScaleformHostMethod::command_heuristic("PlayPopupSound"),
    ScaleformHostMethod::command("PlaySmallTransition"),
    ScaleformHostMethod::command("PlaySound"),
    ScaleformHostMethod::command_heuristic("PlayTabLeftSound"),
    ScaleformHostMethod::command_heuristic("PlayTabRightSound"),
    ScaleformHostMethod::command("PlayZoomSound"),
    ScaleformHostMethod::command_heuristic("PopulateCharacterList"),
    ScaleformHostMethod::command_heuristic("PopulateDLCList"),
    ScaleformHostMethod::command_heuristic("PopulateHelpTopics"),
    ScaleformHostMethod::command_heuristic("PopulateInstalledContentTopics"),
    ScaleformHostMethod::command_heuristic("PopulateLoadList"),
    ScaleformHostMethod::command("PopulatePipboyInfoObj"),
    ScaleformHostMethod::command_heuristic("PopulateSaveList"),
    ScaleformHostMethod::command_heuristic("PurchaseDLC"),
    ScaleformHostMethod::command_heuristic("PurchaseMod"),
    ScaleformHostMethod::command_heuristic("QueueAction"),
    ScaleformHostMethod::command("RefreshMapMarkers"),
    ScaleformHostMethod::command("RegisterComponents"),
    ScaleformHostMethod::command("RegisterMap"),
    ScaleformHostMethod::command("RegisterMovie"),
    ScaleformHostMethod::command("RegisterPerkGridComponents"),
    ScaleformHostMethod::command_heuristic("RegisterSaveLoadPanel"),
    ScaleformHostMethod::command("RegisterTerminalElements"),
    ScaleformHostMethod::command("RemoveHighlight"),
    ScaleformHostMethod::command("RepairSelectedItem"),
    ScaleformHostMethod::command_heuristic("RequestAudioOptions"),
    ScaleformHostMethod::command_heuristic("RequestDisplayOptions"),
    ScaleformHostMethod::command_heuristic("RequestGameplayOptions"),
    ScaleformHostMethod::command_heuristic("RequestHelpText"),
    ScaleformHostMethod::command_heuristic("RequestHelpTitle"),
    ScaleformHostMethod::command_heuristic("RequestInputMappings"),
    ScaleformHostMethod::command_heuristic("RequestInstalledContentText"),
    ScaleformHostMethod::command_heuristic("RequestInstalledContentTitle"),
    ScaleformHostMethod::command_heuristic("RequestRefreshInstallProgress"),
    ScaleformHostMethod::command_heuristic("ResetControlsToDefaults"),
    ScaleformHostMethod::command_heuristic("ReturnFromDLC"),
    ScaleformHostMethod::command("RevertChanges"),
    ScaleformHostMethod::command_heuristic("SaveSettings"),
    ScaleformHostMethod::command("ScrapItem"),
    ScaleformHostMethod::command("SelectHackingWord"),
    ScaleformHostMethod::command("SelectItem"),
    ScaleformHostMethod::command("SelectPerk"),
    ScaleformHostMethod::command("SendTutorialEvent"),
    ScaleformHostMethod::command_heuristic("SetBackgroundVisible"),
    ScaleformHostMethod::command_heuristic("SetBumpersRepeat"),
    ScaleformHostMethod::command_heuristic("SetCurrentCharacter"),
    ScaleformHostMethod::command_heuristic("SetDetailColor"),
    ScaleformHostMethod::command_heuristic("SetDetailIntensity"),
    ScaleformHostMethod::command_heuristic("SetHairHighlight"),
    ScaleformHostMethod::command("SetItemSelectValuesForComponents"),
    ScaleformHostMethod::command("SetName"),
    ScaleformHostMethod::command("SetPlayerMarker"),
    ScaleformHostMethod::command("SetQuestActive"),
    ScaleformHostMethod::command("SetQuickkey"),
    ScaleformHostMethod::request("ShouldShowTagForSearchButton"),
    ScaleformHostMethod::command_heuristic("ShowChangeUser"),
    ScaleformHostMethod::command_heuristic("ShowContinueSecondPanel"),
    ScaleformHostMethod::command_heuristic("ShowCreditMenu"),
    ScaleformHostMethod::command("ShowItem"),
    ScaleformHostMethod::command("ShowPerksMenu"),
    ScaleformHostMethod::command_heuristic("ShowPlatformHelp"),
    ScaleformHostMethod::command("ShowQuestOnMap"),
    ScaleformHostMethod::command("ShowWorkshopOnMap"),
    ScaleformHostMethod::command("SortItemList"),
    ScaleformHostMethod::command_heuristic("StartBodyEdit"),
    ScaleformHostMethod::command("StartBuildConfirm"),
    ScaleformHostMethod::command("StartItemSelection"),
    ScaleformHostMethod::command_heuristic("StartNewGame"),
    ScaleformHostMethod::command_heuristic("StartPlayback"),
    ScaleformHostMethod::command_heuristic("StartRemapMode"),
    ScaleformHostMethod::command("StartRotate3DItem"),
    ScaleformHostMethod::command_heuristic("StartWaiting"),
    ScaleformHostMethod::command("StopPerkSound"),
    ScaleformHostMethod::command("SwitchBaseItem"),
    ScaleformHostMethod::command("SwitchMod"),
    ScaleformHostMethod::command("ToggleComponentFavorite"),
    ScaleformHostMethod::command("ToggleFavoriteMod"),
    ScaleformHostMethod::command("ToggleItemEquipped"),
    ScaleformHostMethod::command("ToggleRadioStationActiveStatus"),
    ScaleformHostMethod::command_heuristic("UndoLastAction"),
    ScaleformHostMethod::command("UnregisterMap"),
    ScaleformHostMethod::command_heuristic("UpdateDLC"),
    ScaleformHostMethod::command("UpdateRequirements"),
    ScaleformHostMethod::command_heuristic("UpsellPressed"),
    ScaleformHostMethod::command("UseRadaway"),
    ScaleformHostMethod::command("UseStimpak"),
    ScaleformHostMethod::command("ValidateHackingWord"),
    ScaleformHostMethod::command_heuristic("WeightPointChange"),
    ScaleformHostMethod::command("ZoomIn"),
    ScaleformHostMethod::command("ZoomOut"),
    ScaleformHostMethod::command_heuristic("attemptCloseManager"),
    ScaleformHostMethod::command("closeHolotape"),
    ScaleformHostMethod::command("closeMenu"),
    ScaleformHostMethod::command_heuristic("confirmCloseManager"),
    ScaleformHostMethod::command("confirmInvest"),
    ScaleformHostMethod::command_heuristic("confirmResetPoints"),
    ScaleformHostMethod::command("executeCommand"),
    ScaleformHostMethod::command("exitMenu"),
    ScaleformHostMethod::request("getButtonFromUserEvent"),
    ScaleformHostMethod::request("getHighscore"),
    ScaleformHostMethod::request("getItemValue"),
    ScaleformHostMethod::request_heuristic("getSaveData"),
    ScaleformHostMethod::request("getScrollSpeed"),
    ScaleformHostMethod::request("getSelectedItemEquippable"),
    ScaleformHostMethod::request("getSelectedItemEquipped"),
    ScaleformHostMethod::request_heuristic("getTextReplaceID"),
    ScaleformHostMethod::request_heuristic("getTextReplaceValue"),
    ScaleformHostMethod::command_heuristic("initMenu"),
    ScaleformHostMethod::command("inspectItem"),
    ScaleformHostMethod::command_heuristic("modValue"),
    ScaleformHostMethod::command_heuristic("notifyScripts"),
    ScaleformHostMethod::command("onAcceptPress"),
    ScaleformHostMethod::command("onBackButtonHandled"),
    ScaleformHostMethod::command("onButtonPress"),
    ScaleformHostMethod::command("onButtonRelease"),
    ScaleformHostMethod::command_heuristic("onCancel"),
    ScaleformHostMethod::command("onCancelPress"),
    ScaleformHostMethod::command("onComponentViewToggle"),
    ScaleformHostMethod::command_heuristic("onContinuePress"),
    ScaleformHostMethod::command_heuristic("onDisabledLoadPress"),
    ScaleformHostMethod::command("onFadeDone"),
    ScaleformHostMethod::command("onGPSModeButtonClicked"),
    ScaleformHostMethod::command("onGridAddedToStage"),
    ScaleformHostMethod::command_heuristic("onHUDColorUpdate"),
    ScaleformHostMethod::command("onHideComplete"),
    ScaleformHostMethod::command("onIntroAnimComplete"),
    ScaleformHostMethod::command("onInvItemSelection"),
    ScaleformHostMethod::command_heuristic("onLocationConfirm"),
    ScaleformHostMethod::command("onManualModeButtonClicked"),
    ScaleformHostMethod::command("onMenuLoadComplete"),
    ScaleformHostMethod::command("onModalOpen"),
    ScaleformHostMethod::command("onNewPage"),
    ScaleformHostMethod::command_heuristic("onNewPress"),
    ScaleformHostMethod::command("onNewTab"),
    ScaleformHostMethod::command("onPerksTabClose"),
    ScaleformHostMethod::command("onPerksTabOpen"),
    ScaleformHostMethod::command_heuristic("onPipboyColorUpdate"),
    ScaleformHostMethod::command("onQuestSelection"),
    ScaleformHostMethod::command_heuristic("onQuitPress"),
    ScaleformHostMethod::command_heuristic("onQuitToDesktopPress"),
    ScaleformHostMethod::command("onScanButtonClicked"),
    ScaleformHostMethod::command_heuristic("onSettingsValueChange"),
    ScaleformHostMethod::command("onShowHotKeys"),
    ScaleformHostMethod::command("onSwitchBetweenWorldLocalMap"),
    ScaleformHostMethod::command("pauseRegisteredSound"),
    ScaleformHostMethod::command("playActionAnim"),
    ScaleformHostMethod::command_heuristic("playLeftAnim"),
    ScaleformHostMethod::command("playRegisteredSound"),
    ScaleformHostMethod::command_heuristic("playRightAnim"),
    ScaleformHostMethod::command("playSound"),
    ScaleformHostMethod::command_heuristic("populateCaravanList"),
    ScaleformHostMethod::command("registerObjects"),
    ScaleformHostMethod::command("registerSound"),
    ScaleformHostMethod::command("requestCredits"),
    ScaleformHostMethod::command_heuristic("requestLoadingText"),
    ScaleformHostMethod::command("sendXButton"),
    ScaleformHostMethod::command("sendYButton"),
    ScaleformHostMethod::command("setHighscore"),
    ScaleformHostMethod::command_heuristic("setSaveData"),
    ScaleformHostMethod::command("show3D"),
    ScaleformHostMethod::command("sortItems"),
    ScaleformHostMethod::command_heuristic("startEditText"),
    ScaleformHostMethod::command("stopRegisteredSound"),
    ScaleformHostMethod::command("takeAllItems"),
    ScaleformHostMethod::command("toggleMovementToDirectional"),
    ScaleformHostMethod::command("toggleSelectedItemEquipped"),
    ScaleformHostMethod::command("transferItem"),
    ScaleformHostMethod::command_heuristic("tryCloseMenu"),
    ScaleformHostMethod::command("updateItem3D"),
    ScaleformHostMethod::command("updateItemPickpocketInfo"),
    ScaleformHostMethod::command("updateSortButtonLabel"),
    ScaleformHostMethod::command("useQuickkey"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// `find`/`contains` binary-search `methods()`, so every
    /// profile's array must stay in strict ascending `str::cmp` order — a
    /// manually inserted entry that lands even one position out of place
    /// silently breaks lookups for names that happen to binary-search past
    /// it, with no compiler or runtime error to catch it. #2966 regenerated
    /// the 269-entry Fallout 4 array by hand; this pins the invariant that
    /// makes doing so safe.
    fn assert_sorted_and_unique(methods: &[ScaleformHostMethod]) {
        for window in methods.windows(2) {
            assert!(
                window[0].name < window[1].name,
                "catalog out of order (or duplicated) around {:?} / {:?} — \
                 find()/contains() binary-search this array and require \
                 strict ascending order",
                window[0].name,
                window[1].name,
            );
        }
    }

    #[test]
    fn skyrim_catalog_is_sorted_and_unique() {
        assert_sorted_and_unique(SKYRIM_SKYUI_METHODS);
    }

    #[test]
    fn fallout4_catalog_is_sorted_and_unique() {
        assert_sorted_and_unique(FALLOUT4_BGS_CODE_OBJECT_METHODS);
    }

    /// #3773 — pins the exact provenance split #2966's commit recorded:
    /// 138 `Measured` (F4CF-reconstructed) + 131 `HeuristicNamePrefix`
    /// (the corpus-sweep addition), derived here by re-deriving the exact
    /// same partition the fix itself was built from (`git show 0a87ca54`'s
    /// before/after name sets) — a regression back toward "no marker at
    /// all", or a future addition that doesn't call the right constructor,
    /// changes this count.
    #[test]
    fn fallout4_catalog_provenance_split_matches_the_2966_sweep() {
        let measured = FALLOUT4_BGS_CODE_OBJECT_METHODS
            .iter()
            .filter(|m| m.provenance == ScaleformKindProvenance::Measured)
            .count();
        let heuristic = FALLOUT4_BGS_CODE_OBJECT_METHODS
            .iter()
            .filter(|m| m.provenance == ScaleformKindProvenance::HeuristicNamePrefix)
            .count();
        assert_eq!(measured, 138, "the original F4CF-reconstructed entries");
        assert_eq!(heuristic, 131, "the #2966 corpus-sweep-added entries");
        assert_eq!(FALLOUT4_BGS_CODE_OBJECT_METHODS.len(), measured + heuristic);
    }

    /// #3103/#5274 — the Skyrim array is entirely `Measured`: 74 entries
    /// whose `kind` is a measured protocol fact (SkyUI's fourth-argument
    /// callback test, read off its sources) plus the 68 the corpus sweep
    /// found, every one of which #4721's scanner measured at its call
    /// site (16 four-argument requests, 125 two-argument commands across
    /// the corpus, no mixed arity). #4720 first promoted the two
    /// name-coincident four-argument sites; #5274 promoted the rest on
    /// the same rule over their own measured arities.
    ///
    /// Pinned exactly, so the all-measured state cannot erode silently:
    /// a new entry has to come with measured evidence, and a revert to
    /// the name-prefix heuristic for any Skyrim name fails here.
    #[test]
    fn skyrim_catalog_is_fully_measured() {
        let total = SKYRIM_SKYUI_METHODS.len();
        let measured = SKYRIM_SKYUI_METHODS
            .iter()
            .filter(|m| m.provenance == ScaleformKindProvenance::Measured)
            .count();
        assert_eq!(
            total, 143,
            "the 142 Skyrim SE entries plus LE's `ToggleFavorite` (#6826)"
        );
        assert_eq!(
            measured, 143,
            "#5274: every sweep entry is typed by its measured arity — the \
             name-prefix heuristic no longer classifies any Skyrim name"
        );
    }

    /// The names the prefix heuristic used to single out keep the kinds
    /// their measured arities give them: `GetMouseButtonFor…` and
    /// `ShouldShowMod` are four-argument requests, and `Cancel` — the
    /// camelCase-boundary case that must NOT match `Can*` — stays a
    /// command by its two-argument sites. If a future edit re-introduces
    /// prefix-based typing and drops the boundary rule, `Cancel`,
    /// `CharacterSelected` and friends silently become requests; this
    /// pins the measured outcome against exactly that.
    #[test]
    fn the_skyrim_measured_kinds_match_their_call_site_arities() {
        for (name, expected) in [
            ("GetMouseButtonForSetDestination", ScaleformHostMethodKind::Request),
            ("ShouldShowMod", ScaleformHostMethodKind::Request),
            ("Cancel", ScaleformHostMethodKind::Command),
            ("CharacterSelected", ScaleformHostMethodKind::Command),
        ] {
            let entry = SKYRIM_SKYUI_METHODS
                .iter()
                .find(|m| m.name == name)
                .unwrap_or_else(|| panic!("{name} is cataloged"));
            assert_eq!(
                entry.kind, expected,
                "{name}: its measured call-site arity types it {expected:?} (#5274)"
            );
            assert_eq!(
                entry.provenance,
                ScaleformKindProvenance::Measured,
                "{name}: promoted off the prefix heuristic with the rest of the sweep (#5274)"
            );
        }
    }
}
