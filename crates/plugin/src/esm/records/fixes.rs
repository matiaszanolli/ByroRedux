//! Built-in fix catalog: community-patch parity in core (builtin-fixes.md).
//!
//! The catalog and its diagnostics are available for explicit tests. The
//! loader does not apply these entries. A future load-order integration
//! would run after official masters and before user overrides (§5.1).

use crate::esm::reader::GameKind;
use crate::esm::records::EsmIndex;
use byroredux_core::character::CharacterRulesProfile;

/// The class of a fix: a genuine defect, or a contested restoration of
/// intent that can be toggled off alone (§8 Q2, decided: on by default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FixClass {
    /// A genuine defect: vanilla behaviour is wrong, the community agrees.
    #[default]
    Defect,
    /// Intent: disputed by some players; can be disabled per-profile.
    Intent,
}

/// Where a fix lives in Redux (§2). Phase 1 only builds `Record`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FixKind {
    #[default]
    Record,
    Engine,
    Script,
    Asset,
}

/// The state of a fix in the catalog (§3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FixState {
    /// Surveyed but not yet implemented.
    #[default]
    Pending,
    /// Implemented: the fix runs in the fold and has a test.
    Implemented,
    /// The defect does not exist in Redux (e.g. no fixed-size stack).
    NotApplicable,
    /// Blocked: the target field is not yet decoded by the parser.
    Blocked,
}

/// What a fix corrects: a typed record field. Phase 1 supports game
/// settings (GMST/GLOB records); other record kinds extend this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixTarget {
    /// A game setting resolved by EditorID (`game_settings_by_edid`).
    GameSetting { editor_id: &'static str },
    /// An NPC record field by FormID (Phase 2+).
    NpcField { form_id: u32, field: &'static str },
    /// An actor value on a record (Phase 2+).
    ActorValue {
        form_id: u32,
        actor_value: &'static str,
    },
}

/// The precondition a target must still satisfy for the fix to apply
/// (FIX-006). A mismatch skips the fix with a diagnostic; the fix never
/// forces a value onto already-corrected or modded content.
#[derive(Debug, Clone, PartialEq)]
pub enum Precondition {
    /// The game setting's float value still equals `expected`.
    SettingEquals {
        editor_id: &'static str,
        expected: f32,
    },
}

/// The absolute correction to apply (FIX-007). Never a delta: applying the
/// fix to already-fixed content changes nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum Correction {
    /// Set the game setting's float value to `replacement`.
    SettingSet {
        editor_id: &'static str,
        replacement: f32,
    },
}

/// The outcome of applying one fix to one merged index.
#[derive(Debug, Clone, PartialEq)]
pub enum FixOutcome {
    /// The fix applied: precondition held, correction set.
    Applied,
    /// The fix was skipped: the target's value no longer matches the
    /// expected vanilla value (already fixed, a different build, or a mod).
    SkippedPreconditionMismatch { found: f32 },
    /// The fix is blocked on this game/build.
    Blocked,
    /// The fix is not applicable to this game.
    NotApplicable,
}

/// One entry in the per-profile diagnostic report (FIX-009).
#[derive(Debug, Clone, PartialEq)]
pub struct FixEntry {
    pub id: &'static str,
    pub game: GameKind,
    pub class: FixClass,
    pub kind: FixKind,
    pub state: FixState,
    pub source: &'static str,
    pub target_master: &'static str,
    pub target_form_id: u32,
    pub outcome: FixOutcome,
}

/// The per-profile report: which fixes applied, which were skipped and why.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FixReport {
    pub entries: Vec<FixEntry>,
}

impl FixReport {
    pub fn applied(&self) -> impl Iterator<Item = &FixEntry> {
        self.entries
            .iter()
            .filter(|e| matches!(e.outcome, FixOutcome::Applied))
    }
    pub fn skipped(&self) -> impl Iterator<Item = &FixEntry> {
        self.entries
            .iter()
            .filter(|e| matches!(e.outcome, FixOutcome::SkippedPreconditionMismatch { .. }))
    }
    pub fn blocked(&self) -> impl Iterator<Item = &FixEntry> {
        self.entries
            .iter()
            .filter(|e| matches!(e.outcome, FixOutcome::Blocked))
    }
}

/// One fix catalog entry (§4). Field names match the spec's `FixRecord`.
#[derive(Debug, Clone)]
pub struct FixRecord {
    /// Stable namespaced ID, e.g. `"fnv.record.fcombatdistance"`; never reused.
    pub id: &'static str,
    /// The game kind this fix applies to.
    pub game: GameKind,
    /// Defect or intent (§3, §8 Q2).
    pub class: FixClass,
    /// Where the fix lives (§2).
    pub kind: FixKind,
    /// Implementation state (§3).
    pub state: FixState,
    /// Citation: project, version, changelog/tracker reference (FIX-003).
    pub source: &'static str,
    /// The owning master's filename, e.g. `"FalloutNV.esm"`. Record targets
    /// use the owning master's filename plus local FormID — the identity the
    /// load-order remap reads from, so an entry stays valid under any load
    /// order (§4).
    pub target_master: &'static str,
    /// Local FormID in `target_master`, or zero for an absent target.
    pub target_form_id: u32,
    /// What to correct.
    pub target: FixTarget,
    /// The vanilla value the target must still hold (FIX-006).
    pub precondition: Precondition,
    /// The absolute replacement value (FIX-007).
    pub correction: Correction,
    /// Path of the regression test (FIX-008).
    pub test: Option<&'static str>,
}

/// The fix registry: all catalog entries for all games, plus the diagnostic
/// report from the last fold.
#[derive(Debug, Clone, Default)]
pub struct FixRegistry {
    /// Every fix, all games, in catalog order.
    fixes: Vec<FixRecord>,
    /// The report from the most recent fold application.
    pub report: FixReport,
}

impl FixRegistry {
    /// Empty registry: no fixes registered yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register one fix. Panics on duplicate IDs (IDs are stable and never
    /// reused, so a duplicate is a programming error).
    pub fn register(&mut self, fix: FixRecord) {
        assert!(
            self.fixes.iter().all(|f| f.id != fix.id),
            "duplicate fix ID {:?} — fix IDs are never reused",
            fix.id
        );
        self.fixes.push(fix);
    }

    /// All fixes for `game`, in catalog order.
    pub fn for_game(&self, game: GameKind) -> impl Iterator<Item = &FixRecord> {
        self.fixes.iter().filter(move |f| f.game == game)
    }

    /// All fixes, all games.
    pub fn all(&self) -> &[FixRecord] {
        &self.fixes
    }
}

/// Apply every `Implemented` fix for `game` to `merged`, after the official
/// content is merged and before user plugins merge (FIX-005). Returns the
/// per-profile diagnostic report (FIX-009).
///
/// Preconditions are checked against the merged index as it stands after
/// official content; corrections set absolute values. A user plugin merged
/// afterward replaces a corrected record like any other override.
pub fn apply_record_errata(
    registry: &FixRegistry,
    merged: &mut EsmIndex,
    game: GameKind,
) -> FixReport {
    let mut report = FixReport::default();

    let master = base_master_for(game, merged.character_rules);
    for fix in registry
        .for_game(game)
        .filter(|fix| fix.target_master.eq_ignore_ascii_case(master))
    {
        let outcome = match fix.state {
            FixState::Implemented => apply_one_fix(merged, fix),
            FixState::NotApplicable => FixOutcome::NotApplicable,
            FixState::Pending | FixState::Blocked => FixOutcome::Blocked,
        };
        report.entries.push(FixEntry {
            id: fix.id,
            game: fix.game,
            class: fix.class,
            kind: fix.kind,
            state: fix.state,
            source: fix.source,
            target_master: fix.target_master,
            target_form_id: fix.target_form_id,
            outcome,
        });
    }

    report
}

/// Apply one implemented fix to `merged`, checking its precondition first.
fn apply_one_fix(merged: &mut EsmIndex, fix: &FixRecord) -> FixOutcome {
    let FixTarget::GameSetting { editor_id } = fix.target else {
        return FixOutcome::Blocked;
    };
    let Precondition::SettingEquals {
        editor_id: check,
        expected,
    } = fix.precondition;
    let Correction::SettingSet {
        editor_id: write,
        replacement,
    } = fix.correction;
    if check != editor_id || write != editor_id {
        return FixOutcome::Blocked;
    }
    // Use the winning remapped record. A missing lookup must never write
    // the nominal local FormID into an unrelated load-order slot.
    let Some(setting) = merged
        .game_settings_by_edid
        .get(&editor_id.to_ascii_lowercase())
        .and_then(|id| merged.game_settings.get_mut(id))
    else {
        return FixOutcome::NotApplicable;
    };
    let crate::esm::records::SettingValue::Float(current) = &mut setting.value else {
        return FixOutcome::Blocked;
    };
    if *current != expected {
        return FixOutcome::SkippedPreconditionMismatch { found: *current };
    }
    *current = replacement;
    FixOutcome::Applied
}

/// The parser shares a binary layout for Fallout 3 and New Vegas. Their
/// character profiles distinguish the two masters.
pub fn base_master_for(game: GameKind, profile: CharacterRulesProfile) -> &'static str {
    match game {
        GameKind::Fallout3NV if profile == CharacterRulesProfile::FALLOUT3 => "Fallout3.esm",
        GameKind::Oblivion => "Oblivion.esm",
        GameKind::Fallout3NV => "FalloutNV.esm",
        GameKind::Skyrim => "Skyrim.esm",
        GameKind::Fallout4 => "Fallout4.esm",
        GameKind::Fallout76 => "SeventySix.esm",
        GameKind::Starfield => "Starfield.esm",
    }
}

/// Surveyed records, including findings that need no correction.
pub fn catalog() -> FixRegistry {
    let mut reg = FixRegistry::new();
    // The New Vegas master does not author this GMST. The 128-unit default
    // belongs to the profile. A plugin may supply its own setting.
    reg.register(FixRecord {
        id: "fnv.record.fcombatdistance",
        game: GameKind::Fallout3NV,
        class: FixClass::Defect,
        kind: FixKind::Record,
        state: FixState::NotApplicable,
        source: "FalloutNV.esm GMST census and LMC-SET-002 melee_reach_is_the_load_orders_combat_distance",
        target_master: "FalloutNV.esm",
        target_form_id: 0,
        target: FixTarget::GameSetting { editor_id: "fCombatDistance" },
        precondition: Precondition::SettingEquals { editor_id: "fCombatDistance", expected: 128.0 },
        correction: Correction::SettingSet { editor_id: "fCombatDistance", replacement: 128.0 },
        test: Some("crates/plugin/src/esm/records/fixes.rs::tests::fnv_fcombatdistance_corpus"),
    });
    reg
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::records::{GameSetting, SettingValue};

    fn synthetic_fix() -> FixRecord {
        FixRecord {
            id: "fnv.record.test",
            game: GameKind::Fallout3NV,
            class: FixClass::Defect,
            kind: FixKind::Record,
            state: FixState::Implemented,
            source: "synthetic test fixture",
            target_master: "FalloutNV.esm",
            target_form_id: 0x456,
            target: FixTarget::GameSetting { editor_id: "fTest" },
            precondition: Precondition::SettingEquals {
                editor_id: "fTest",
                expected: 128.0,
            },
            correction: Correction::SettingSet {
                editor_id: "fTest",
                replacement: 200.0,
            },
            test: None,
        }
    }

    fn fixture(value: f32) -> EsmIndex {
        let mut index = EsmIndex {
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        index.insert_game_setting(GameSetting {
            form_id: 0x0200_0456,
            editor_id: "fTest".into(),
            value: SettingValue::Float(value),
        });
        index
    }

    #[test]
    fn base_master_names_match_the_profile_esm_fields() {
        use CharacterRulesProfile as Profile;
        assert_eq!(
            base_master_for(GameKind::Fallout3NV, Profile::FALLOUT3),
            "Fallout3.esm"
        );
        assert_eq!(
            base_master_for(GameKind::Fallout3NV, Profile::FALLOUT_NEW_VEGAS),
            "FalloutNV.esm"
        );
        assert_eq!(
            base_master_for(GameKind::Oblivion, Profile::OBLIVION),
            "Oblivion.esm"
        );
        assert_eq!(
            base_master_for(GameKind::Skyrim, Profile::SKYRIM),
            "Skyrim.esm"
        );
        assert_eq!(
            base_master_for(GameKind::Fallout4, Profile::FALLOUT4),
            "Fallout4.esm"
        );
    }

    #[test]
    #[should_panic(expected = "duplicate fix ID")]
    fn fix_ids_are_never_duplicated() {
        let mut reg = FixRegistry::new();
        reg.register(synthetic_fix());
        reg.register(synthetic_fix());
    }

    #[test]
    fn applied_fix_is_idempotent() {
        let mut reg = FixRegistry::new();
        reg.register(synthetic_fix());
        let mut index = fixture(128.0);
        let report = apply_record_errata(&reg, &mut index, GameKind::Fallout3NV);
        assert_eq!(report.applied().count(), 1);
        assert_eq!(index.game_setting_float("fTest"), Some(200.0));
        assert_eq!(index.game_settings_by_edid["ftest"], 0x0200_0456);
        assert_eq!(index.game_settings.len(), 1);
        let again = apply_record_errata(&reg, &mut index, GameKind::Fallout3NV);
        assert_eq!(again.skipped().count(), 1);
        assert_eq!(index.game_setting_float("fTest"), Some(200.0));
    }

    #[test]
    fn fallout3_does_not_receive_new_vegas_fixes() {
        let mut reg = FixRegistry::new();
        reg.register(synthetic_fix());
        let mut index = fixture(128.0);
        index.character_rules = CharacterRulesProfile::FALLOUT3;
        assert!(apply_record_errata(&reg, &mut index, GameKind::Fallout3NV)
            .entries
            .is_empty());
        assert_eq!(index.game_setting_float("fTest"), Some(128.0));
    }

    #[test]
    fn precondition_mismatch_skips_the_fix() {
        let mut reg = FixRegistry::new();
        reg.register(synthetic_fix());
        let mut index = fixture(150.0);
        let report = apply_record_errata(&reg, &mut index, GameKind::Fallout3NV);
        assert_eq!(report.skipped().count(), 1);
        assert_eq!(index.game_setting_float("fTest"), Some(150.0));
    }

    #[test]
    fn pending_fixes_are_not_applied() {
        let mut reg = FixRegistry::new();
        reg.register(FixRecord {
            state: FixState::Pending,
            ..synthetic_fix()
        });
        let mut index = fixture(128.0);
        let report = apply_record_errata(&reg, &mut index, GameKind::Fallout3NV);
        assert_eq!(report.blocked().count(), 1);
        assert_eq!(index.game_setting_float("fTest"), Some(128.0));
    }

    #[test]
    fn surveyed_catalog_does_not_change_a_plugins_combat_distance() {
        let mut index = fixture(128.0);
        index.insert_game_setting(GameSetting {
            form_id: 0x0100_0456,
            editor_id: "fCombatDistance".into(),
            value: SettingValue::Float(175.0),
        });
        let report = apply_record_errata(&catalog(), &mut index, GameKind::Fallout3NV);
        assert_eq!(report.entries.len(), 1);
        assert_eq!(report.entries[0].outcome, FixOutcome::NotApplicable);
        assert_eq!(index.game_setting_float("fCombatDistance"), Some(175.0));
    }

    #[test]
    #[ignore = "needs FalloutNV.esm on disk"]
    fn fnv_fcombatdistance_corpus() {
        let data = std::fs::read(crate::esm::test_paths::fnv_esm()).expect("read FalloutNV.esm");
        let mut index = crate::esm::records::parse_esm(&data).expect("parse FalloutNV.esm");
        assert_eq!(index.game_setting_float("fCombatDistance"), None);
        let report = apply_record_errata(&catalog(), &mut index, GameKind::Fallout3NV);
        assert_eq!(report.entries.len(), 1);
        assert_eq!(report.entries[0].outcome, FixOutcome::NotApplicable);
        assert_eq!(index.game_setting_float("fCombatDistance"), None);
    }
}
