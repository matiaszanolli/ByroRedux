//! CHARAL character components: level, perks, provenance, faction reputation.
//!
//! The structural per-actor state layered over the numeric
//! [`ActorValues`](crate::ecs::components::ActorValues) substrate. Sparse
//! storage — only actors carry them. (Defined here, with the rest of CHARAL,
//! mirroring how `AnimationPlayer` lives in the `animation` module.)

use crate::character::reputation::{FactionRepThresholds, ReputationStanding, REPUTATION_AXIS_MAX};
use crate::ecs::sparse_set::SparseSetStorage;
use crate::ecs::storage::Component;

/// An actor's level and progress toward the next. Universal: Fallout drives
/// it with XP, TES with skill use — both still have a level + an accumulator.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct CharacterLevel {
    /// Current level.
    pub level: u16,
    /// Experience accumulated toward the **next** level (resets on level-up;
    /// compared against `LevelingModel::xp_to_next`). `u32` is ample — the
    /// per-level threshold never approaches `u32::MAX` even at FO4 extremes,
    /// and storing per-level progress (not cumulative) keeps it bounded.
    pub xp: u32,
}

impl Component for CharacterLevel {
    type Storage = SparseSetStorage<Self>;
}

/// One level the player has earned and not yet taken (Oblivion; OSL-LVL-003, OSL-LVL-005): the attribute
/// tallies frozen at the tenth major increase that made it (V13: that increase is in them), and the
/// attributes the player has picked for it so far (`levelup attr`, up to three). Each pending level uses
/// its own tallies; a rank-up after the freeze counts toward the next level.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct PendingLevel {
    /// Rank-ups per governing attribute (index = Oblivion attribute code), frozen when the level became pending.
    pub tallies: [u16; 8],
    /// Attribute codes chosen for this level, in pick order, without repeats.
    pub picks: Vec<u8>,
}

impl PendingLevel {
    /// The bonus the level offers attribute code `attribute`: `leveling`'s band for its frozen tally
    /// ([`LevelingModel::attribute_bonus`](crate::character::LevelingModel::attribute_bonus), the load order's
    /// `iLevelUpXXMult` settings, #7196), or 0 under a model that does not level by skill use.
    #[must_use]
    pub fn bonus(&self, attribute: usize, leveling: &crate::character::LevelingModel) -> u8 {
        leveling.attribute_bonus(self.tallies.get(attribute).copied().unwrap_or(0)).unwrap_or(0)
    }
}

/// Classic-TES skill-use leveling's running tally (Oblivion; PRD `oblivion-skill-use-leveling`
/// OSL-LVL-002, OSL-LVL-003, OSL-SAVE-001): what the skill rank-ups since the last level-up add up to, and
/// the levels they have already earned. A rank-up of *any* governed skill adds to its attribute's tally
/// (the attribute bonus at level-up reads it), and a rank-up of a *major* skill also counts toward the level.
/// Every `major_skill_ups_per_level`-th major increase freezes the tallies into a [`PendingLevel`] and
/// starts a fresh set (`Oblivion.exe` `0x65fb30`, a new node of the list at `player + 0x5b4`). The player only.
///
/// The banked experience is not here: it is the per-skill `SkillProgress`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct SkillUseLevel {
    /// Major-skill increases not yet spent on a level. Counted after the attribute tally of the same rank-up
    /// (V13); each level taken subtracts `major_skill_ups_per_level`.
    pub major_increases: u16,
    /// Rank-ups per governing attribute since the last freeze, indexed by the Oblivion attribute code
    /// (Strength 0 … Luck 7, see [`SkillUseLevel::attribute_index`]).
    pub attribute_tallies: [u16; 8],
    /// The levels earned and not yet taken, oldest first.
    pub pending: Vec<PendingLevel>,
}

impl Component for SkillUseLevel {
    type Storage = SparseSetStorage<Self>;
}

impl SkillUseLevel {
    /// The Oblivion actor-value code of a TES attribute (`0` Strength,
    /// `1` Intelligence, `2` Willpower, `3` Agility, `4` Speed, `5` Endurance,
    /// `6` Personality, `7` Luck): the index of its tally. `None` for a
    /// Fallout-only attribute.
    #[must_use]
    pub const fn attribute_index(attribute: crate::character::Attribute) -> Option<usize> {
        use crate::character::Attribute::*;
        match attribute {
            Strength => Some(0),
            Intelligence => Some(1),
            Willpower => Some(2),
            Agility => Some(3),
            Speed => Some(4),
            Endurance => Some(5),
            Personality => Some(6),
            Luck => Some(7),
            Perception | Charisma => None,
        }
    }

    /// Record one rank-up: `governing` is the index of the skill's governing attribute
    /// ([`Self::attribute_index`]), `major` whether the skill is one of the class's major skills, and
    /// `per_level` the major increases a level takes (`LevelingModel::SkillUse::major_skill_ups_per_level`,
    /// 10). The tally runs before the major count (V13: the tenth major increase counts toward its
    /// attribute's tally); a count that reaches a multiple of `per_level` freezes the tallies as a new
    /// pending level. Returns `true` when it did.
    pub fn record_rank_up(&mut self, governing: Option<usize>, major: bool, per_level: u16) -> bool {
        if let Some(tally) = governing.and_then(|i| self.attribute_tallies.get_mut(i)) {
            *tally = tally.saturating_add(1);
        }
        if !major {
            return false;
        }
        self.major_increases = self.major_increases.saturating_add(1);
        if per_level > 0 && self.major_increases.is_multiple_of(per_level) {
            self.freeze_pending();
            return true;
        }
        false
    }

    /// Freeze the running tallies as a new pending level and start fresh tallies.
    pub fn freeze_pending(&mut self) {
        let tallies = std::mem::take(&mut self.attribute_tallies);
        self.pending.push(PendingLevel { tallies, picks: Vec::new() });
    }
}

/// M47.2 — what the player's level-ups granted and has not spent yet:
/// Fallout 3 / New Vegas skill points (`LevelReward::SkillPoints`), perks, and
/// Skyrim's Health / Magicka / Stamina pool picks.
/// `skill_point_fraction` holds the half point an odd Intelligence leaves on
/// New Vegas ("decimal values on odd Intelligence level gains are saved for
/// the next level" — Fallout wiki *Skill point*).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct LevelUpPoints {
    pub skill_points: u32,
    pub skill_point_fraction: f32,
    pub perk_points: u32,
    /// Skyrim — banked Health / Magicka / Stamina picks: each level grants one
    /// (`LevelingModel::pool_pick_gain` points into the pool the player
    /// chooses). Spent by the `levelup pool` command until a menu exists
    /// (#5916).
    pub pool_picks: u32,
}

impl Component for LevelUpPoints {
    type Storage = SparseSetStorage<Self>;
}

impl LevelUpPoints {
    /// Bank `points` skill points (fractional), carrying the remainder.
    pub fn grant_skill_points(&mut self, points: f32) {
        let total = self.skill_point_fraction + points.max(0.0);
        let whole = total.floor();
        self.skill_points = self.skill_points.saturating_add(whole as u32);
        self.skill_point_fraction = total - whole;
    }
}

/// One owned perk and its current rank. 8 bytes (the `u8` rank pads to the
/// `u32` FormID's alignment — unavoidable without bit-packing, and not worth
/// it for the handful of perks an actor holds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct PerkRank {
    #[cfg_attr(feature = "inspect", serde(with = "crate::stable_form_id"))]
    pub perk_form_id: u32,
    pub rank: u8,
}

/// The perks an actor owns. Iterated by the perk entry-point modifier
/// pipeline, so a contiguous `Vec` (cache-friendly traversal) beats a map;
/// the occasional "owns perk X?" check is a linear scan over the few perks an
/// actor holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct Perks {
    pub entries: Vec<PerkRank>,
}

impl Perks {
    /// Current rank of `perk_form_id`, or `0` if not owned.
    #[inline]
    pub fn rank(&self, perk_form_id: u32) -> u8 {
        self.entries
            .iter()
            .find(|p| p.perk_form_id == perk_form_id)
            .map_or(0, |p| p.rank)
    }

    /// Grant `perk_form_id` at `rank`, or raise an existing entry to it.
    /// Idempotent — sets the rank, never stacks duplicates.
    ///
    /// #2944 — `rank == 0` is a documented no-op, not a stored ghost entry:
    /// `rank()` already returns `0` for both "not owned" and "owned at rank
    /// 0", so inserting a zero-rank entry would be indistinguishable from
    /// not owning the perk while still costing a `Vec` slot. This method
    /// takes no `num_ranks` bound — callers that have the perk's declared
    /// max (from `PerkRecord::num_ranks`) should use [`Self::try_set_rank`]
    /// instead, which also rejects a rank past it.
    pub fn set_rank(&mut self, perk_form_id: u32, rank: u8) {
        if rank == 0 {
            return;
        }
        if let Some(p) = self
            .entries
            .iter_mut()
            .find(|p| p.perk_form_id == perk_form_id)
        {
            p.rank = rank;
        } else {
            self.entries.push(PerkRank { perk_form_id, rank });
        }
    }

    /// [`Self::set_rank`], rejecting a rank the perk doesn't have (#2944).
    ///
    /// `num_ranks` is the perk's own declared maximum
    /// (`PerkRecord::num_ranks`, parsed from `PERK`'s `DATA` sub-record).
    /// Rejects `rank == 0` (see [`Self::set_rank`]'s doc) and
    /// `rank > num_ranks` — a rank beyond the perk's ranks is a bug at the
    /// call site (a level-up path granting a rank the `PERK` record never
    /// defined), not something to silently clamp into range, per the
    /// gating checklist `docs/engine/charal-fo4-ruleset.md` § *Perk
    /// chart* asks `Perks` to validate against. Returns whether the rank
    /// was accepted.
    #[must_use]
    pub fn try_set_rank(&mut self, perk_form_id: u32, rank: u8, num_ranks: u8) -> bool {
        if rank == 0 || rank > num_ranks {
            return false;
        }
        self.set_rank(perk_form_id, rank);
        true
    }

    /// Revoke a perk if held. Returns `true` when removed (#2944's
    /// shape: the caller distinguishes held from absent).
    pub fn remove(&mut self, perk_form_id: u32) -> bool {
        if let Some(i) = self
            .entries
            .iter()
            .position(|p| p.perk_form_id == perk_form_id)
        {
            self.entries.remove(i);
            true
        } else {
            false
        }
    }

    /// Number of distinct perks owned.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` when no perks are owned.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl Component for Perks {
    type Storage = SparseSetStorage<Self>;
}

/// Where an actor's base stats came from — the inputs population consumed and
/// runtime leveling may reuse (TES class governs attribute multipliers; FNV
/// class tag-skills drive growth). `0` = absent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Background {
    pub race_form_id: u32,
    pub class_form_id: u32,
    // birthsign / traits (TES / Starfield) join here when those games land.
}

impl Component for Background {
    type Storage = SparseSetStorage<Self>;
}

/// One faction's accrued Fame/Infamy — the storage cell the
/// [`ReputationStanding`] classifier reads. The axes accrue independently
/// (earning one never lowers the other); only a script takes points back
/// ([`FactionReputation::remove_fame`], `set_*`, `reset`). 8 bytes (`u32` FormID + two `u16`); the vanilla maximum
/// threshold is 100, so `u16` is ample headroom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct FactionStanding {
    #[cfg_attr(feature = "inspect", serde(with = "crate::stable_form_id"))]
    pub repu_form_id: u32,
    pub fame: u16,
    pub infamy: u16,
}

/// What a hit did to an actor's body that scripts can ask about (VATS-LIMB-008): which body locations are gone and
/// where the killing blow landed. Saved (VATS-LIMB-009), so a limb recorded gone stays gone across a load.
///
/// A body location is the `BPND` part type (xEdit `wbBodyLocationEnum`): torso 0, head 1 (2), left arm 3 (4),
/// right arm 5 (6), left leg 7 (8, 9), right leg 10 (11, 12), brain 13. `IsLimbGone` answers from [`Self::gone`]
/// and `GetKillingBlowLimb` from [`Self::killing_blow`] (GECK, body locations -1...13).
///
/// The killing blow is recorded whenever a hit that carries its struck part kills (the combat funnel). Nothing
/// marks a part *gone* yet: whether a hit severs or explodes a part is a chance on the weapon (GECK *Weapons*:
/// "The weapon will calculate the chance to sever and explode limbs") that the weapon record decode does not
/// carry, and the engine draws no gore (PRD VATS-NG-005). [`Self::mark_gone`] is the writer a later gore feature
/// calls; until then `IsLimbGone` honestly answers from a record that only a script or tool fills.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct DismemberRecord {
    /// Bit `n` set: the part at body location `n` (0..=13) was severed or exploded.
    pub gone: u16,
    /// The body location the killing blow struck, once an actor has died of a part hit.
    pub killing_blow: Option<u8>,
}

/// The highest body location the record keeps.
pub const MAX_BODY_LOCATION: u8 = 13;

impl DismemberRecord {
    /// Whether the part at `location` is recorded gone (a location past 13 never is).
    #[must_use]
    pub fn is_gone(&self, location: u8) -> bool {
        location <= MAX_BODY_LOCATION && self.gone & (1 << location) != 0
    }

    /// Record the part at `location` as severed or exploded. A location past 13 is ignored.
    pub fn mark_gone(&mut self, location: u8) {
        if location <= MAX_BODY_LOCATION {
            self.gone |= 1 << location;
        }
    }
}

impl Component for DismemberRecord {
    type Storage = SparseSetStorage<Self>;
}

/// Who the player made their character in character creation: the name, sex and race
/// chosen on the screens a game's opening shows (New Vegas's `VCG01`: the TextEdit and
/// RaceSex menus at Doc Mitchell's). It overrides the base record's sex (`ACBS` female flag)
/// and race for the actor that carries it, wherever those are read (`GetIsSex`, `GetIsRace`,
/// the body the player is assembled with). Saved as a replacing column: nothing re-derives a
/// choice, and the player outlives cell reloads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct CharacterIdentity {
    /// The name chosen; empty until the player names the character.
    pub name: String,
    pub female: bool,
    /// The race's FormID.
    #[cfg_attr(feature = "inspect", serde(with = "crate::stable_form_id"))]
    pub race_form_id: u32,
    /// The class a script gave the player (`SetClass`); 0 until one did, meaning the player record's own. Saved here
    /// because `Background`, where every class reader looks, is re-created with the actor and is not (#7348): the
    /// identity sync writes it back, and a load that carries none puts the record's class back. A FormID like the
    /// race, so it is saved as a stable identity too (LMC-SAV-002..004): a class from a plugin that moved still names it.
    #[cfg_attr(feature = "inspect", serde(with = "crate::stable_form_id"))]
    pub class_form_id: u32,
}

impl Component for CharacterIdentity {
    type Storage = SparseSetStorage<Self>;
}

/// An actor's per-faction reputation (the [`reputation`](super::reputation)
/// family's storage half). Player-scoped in practice — NPCs don't accrue it —
/// but a component so it rides the same ECS / save machinery as the rest of
/// CHARAL (saved as a replacing column since #6759: the scripted
/// `AddReputation` / `RemoveReputation` / `SetReputation` commands and the SDK
/// write it, and nothing re-derives it). A contiguous `Vec`: an actor knows a handful of factions, so a
/// linear scan beats a map and stays cache-friendly. Karma needs no analog —
/// it is already an [`ActorValues`](crate::ecs::components::ActorValues) entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct FactionReputation {
    pub entries: Vec<FactionStanding>,
}

impl FactionReputation {
    #[inline]
    fn find(&self, repu_form_id: u32) -> Option<&FactionStanding> {
        self.entries.iter().find(|f| f.repu_form_id == repu_form_id)
    }

    /// Mutable accessor that inserts a zeroed entry if the faction is unknown,
    /// so callers can accumulate without a prior `set`.
    fn entry_mut(&mut self, repu_form_id: u32) -> &mut FactionStanding {
        if let Some(i) = self
            .entries
            .iter()
            .position(|f| f.repu_form_id == repu_form_id)
        {
            &mut self.entries[i]
        } else {
            self.entries.push(FactionStanding {
                repu_form_id,
                fame: 0,
                infamy: 0,
            });
            self.entries.last_mut().unwrap()
        }
    }

    /// Accrued Fame with `repu_form_id` (`0` if unknown).
    #[inline]
    pub fn fame(&self, repu_form_id: u32) -> u16 {
        self.find(repu_form_id).map_or(0, |f| f.fame)
    }

    /// Accrued Infamy with `repu_form_id` (`0` if unknown).
    #[inline]
    pub fn infamy(&self, repu_form_id: u32) -> u16 {
        self.find(repu_form_id).map_or(0, |f| f.infamy)
    }

    /// Add Fame, clamped to the per-axis gameplay
    /// max [`REPUTATION_AXIS_MAX`] of 100. `points` is the already-resolved
    /// bump magnitude (see
    /// [`reputation_bump_points`](super::reputation::reputation_bump_points)).
    pub fn add_fame(&mut self, repu_form_id: u32, points: u16) {
        let e = self.entry_mut(repu_form_id);
        e.fame = e.fame.saturating_add(points).min(REPUTATION_AXIS_MAX);
    }

    /// Add Infamy, clamped to [`REPUTATION_AXIS_MAX`].
    pub fn add_infamy(&mut self, repu_form_id: u32, points: u16) {
        let e = self.entry_mut(repu_form_id);
        e.infamy = e.infamy.saturating_add(points).min(REPUTATION_AXIS_MAX);
    }

    /// Take Fame back (ObScript `RemoveReputation <repu> 1 <bump>`, how a
    /// faction forgets a deed), floored at 0. No-op if the faction is unknown.
    pub fn remove_fame(&mut self, repu_form_id: u32, points: u16) {
        if let Some(e) = self.entries.iter_mut().find(|f| f.repu_form_id == repu_form_id) {
            e.fame = e.fame.saturating_sub(points);
        }
    }

    /// Take Infamy back (`RemoveReputation <repu> 0 <bump>`), like
    /// [`Self::remove_fame`].
    pub fn remove_infamy(&mut self, repu_form_id: u32, points: u16) {
        if let Some(e) = self.entries.iter_mut().find(|f| f.repu_form_id == repu_form_id) {
            e.infamy = e.infamy.saturating_sub(points);
        }
    }

    /// Set Fame outright (ObScript `SetReputation <repu> 1 <points>`), clamped to
    /// [`REPUTATION_AXIS_MAX`]. Unlike [`Self::add_fame`] it may lower it — a script restoring a saved value.
    pub fn set_fame(&mut self, repu_form_id: u32, points: u16) {
        self.entry_mut(repu_form_id).fame = points.min(REPUTATION_AXIS_MAX);
    }

    /// Set Infamy outright (ObScript `SetReputation <repu> 0 <points>`), clamped to [`REPUTATION_AXIS_MAX`].
    pub fn set_infamy(&mut self, repu_form_id: u32, points: u16) {
        self.entry_mut(repu_form_id).infamy = points.min(REPUTATION_AXIS_MAX);
    }

    /// Zero both axes for a faction — the scripted-reset exception (NCR/Legion
    /// story beats, faction-armour disguise). No-op if the faction is unknown.
    pub fn reset(&mut self, repu_form_id: u32) {
        if let Some(f) = self
            .entries
            .iter_mut()
            .find(|f| f.repu_form_id == repu_form_id)
        {
            f.fame = 0;
            f.infamy = 0;
        }
    }

    /// The [`ReputationStanding`] with `repu_form_id` given that faction's
    /// thresholds — bridges the stored Fame/Infamy to the 4×4 classifier.
    #[inline]
    pub fn standing(
        &self,
        repu_form_id: u32,
        thresholds: &FactionRepThresholds,
    ) -> ReputationStanding {
        ReputationStanding::classify(
            u32::from(self.fame(repu_form_id)),
            u32::from(self.infamy(repu_form_id)),
            thresholds,
        )
    }
}

impl Component for FactionReputation {
    type Storage = SparseSetStorage<Self>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perks_set_get_idempotent() {
        let mut p = Perks::default();
        assert_eq!(p.rank(0x100), 0, "unowned → 0");
        p.set_rank(0x100, 1);
        p.set_rank(0x200, 3);
        assert_eq!(p.rank(0x100), 1);
        assert_eq!(p.rank(0x200), 3);
        // Raising an existing perk replaces, doesn't duplicate.
        p.set_rank(0x100, 4);
        assert_eq!(p.rank(0x100), 4);
        assert_eq!(p.len(), 2);
    }

    /// #2944 — `set_rank(id, 0)` must be a true no-op: no ghost entry for an
    /// unowned perk, and no silent revocation of an already-owned one either
    /// (that's what the new `remove` is for).
    #[test]
    fn set_rank_zero_is_a_no_op() {
        let mut p = Perks::default();
        p.set_rank(0x100, 0);
        assert!(
            p.is_empty(),
            "rank 0 on an unowned perk must not insert a ghost entry"
        );

        p.set_rank(0x200, 5);
        p.set_rank(0x200, 0);
        assert_eq!(
            p.rank(0x200),
            5,
            "rank 0 on an owned perk must not change its rank"
        );
        assert_eq!(p.len(), 1);
    }

    /// #2944 — the checked sibling enforces the perk's own declared max
    /// (`PerkRecord::num_ranks`) rather than accepting any `u8`.
    #[test]
    fn try_set_rank_rejects_zero_and_out_of_range() {
        let mut p = Perks::default();

        assert!(p.try_set_rank(0x100, 3, 5), "in range, accepted");
        assert_eq!(p.rank(0x100), 3);

        assert!(!p.try_set_rank(0x100, 6, 5), "past num_ranks, rejected");
        assert_eq!(p.rank(0x100), 3, "rejected write must not change state");

        assert!(!p.try_set_rank(0x100, 0, 5), "rank 0, rejected");
        assert_eq!(p.rank(0x100), 3);

        assert!(p.try_set_rank(0x100, 5, 5), "exactly num_ranks, accepted");
        assert_eq!(p.rank(0x100), 5);
    }

    /// #2944 — `true` iff something was actually removed.
    #[test]
    fn remove_reports_whether_held() {
        let mut p = Perks::default();
        assert!(!p.remove(0x100), "not owned, nothing to remove");

        p.set_rank(0x100, 2);
        assert!(p.remove(0x100));
        assert_eq!(p.rank(0x100), 0, "removed perk reads as unowned");
        assert!(p.is_empty());

        assert!(
            !p.remove(0x100),
            "removing twice reports no-op the second time"
        );
    }

    #[test]
    fn character_level_and_background_are_copy_and_compact() {
        fn assert_copy<T: Copy>() {}
        assert_copy::<CharacterLevel>();
        assert_copy::<Background>();
        assert_copy::<PerkRank>();
        assert!(std::mem::size_of::<CharacterLevel>() <= 8);
        assert_eq!(std::mem::size_of::<PerkRank>(), 8);
        assert_eq!(std::mem::size_of::<Background>(), 8);
    }

    #[test]
    fn defaults_are_empty() {
        assert_eq!(
            CharacterLevel::default(),
            CharacterLevel { level: 0, xp: 0 }
        );
        assert!(Perks::default().is_empty());
        assert_eq!(Background::default().race_form_id, 0);
        assert!(FactionReputation::default().entries.is_empty());
    }

    #[test]
    fn faction_reputation_accumulates_and_classifies() {
        use crate::character::reputation::fnv_faction_thresholds::BROTHERHOOD_OF_STEEL as BOS;
        const F: u32 = 0x1B2A4; // a stand-in faction FormID

        let mut rep = FactionReputation::default();
        assert_eq!(rep.fame(F), 0, "unknown faction reads 0");
        assert_eq!(rep.standing(F, &BOS), ReputationStanding::Neutral);

        // Accrue Fame to Range 2 (BoS r2 = 10) and Infamy to Range 1 (r1 = 3).
        rep.add_fame(F, 7);
        rep.add_fame(F, 5); // 12 total → Range 2
        rep.add_infamy(F, 4); // Range 1
        assert_eq!(rep.fame(F), 12);
        assert_eq!(rep.infamy(F), 4);
        // (Fame 2, Infamy 1) → Smiling Troublemaker.
        assert_eq!(
            rep.standing(F, &BOS),
            ReputationStanding::SmilingTroublemaker
        );

        // Adding clamps at the per-axis max of 100.
        rep.add_fame(F, u16::MAX);
        assert_eq!(rep.fame(F), 100);

        // Scripted reset zeroes both axes → back to Neutral.
        rep.reset(F);
        assert_eq!(rep.fame(F), 0);
        assert_eq!(rep.infamy(F), 0);
        assert_eq!(rep.standing(F, &BOS), ReputationStanding::Neutral);
    }

    #[test]
    fn faction_standing_is_compact() {
        fn assert_copy<T: Copy>() {}
        assert_copy::<FactionStanding>();
        assert_eq!(std::mem::size_of::<FactionStanding>(), 8);
    }
}

#[cfg(test)]
mod skill_use_level_tests {
    use super::*;
    use crate::character::Attribute;

    /// The tally slots are the Oblivion attribute codes, and a Fallout-only
    /// attribute has none.
    #[test]
    fn attributes_index_by_the_oblivion_code() {
        let order = [
            Attribute::Strength,
            Attribute::Intelligence,
            Attribute::Willpower,
            Attribute::Agility,
            Attribute::Speed,
            Attribute::Endurance,
            Attribute::Personality,
            Attribute::Luck,
        ];
        for (code, attribute) in order.into_iter().enumerate() {
            assert_eq!(SkillUseLevel::attribute_index(attribute), Some(code));
        }
        assert_eq!(SkillUseLevel::attribute_index(Attribute::Perception), None);
    }

    /// OSL-LVL-002: any rank-up adds to its attribute's tally; only a major
    /// one counts toward the level.
    #[test]
    fn a_major_rank_up_counts_toward_the_level_and_any_one_tallies() {
        let mut level = SkillUseLevel::default();
        level.record_rank_up(Some(0), true, 10);
        level.record_rank_up(Some(0), false, 10);
        level.record_rank_up(Some(5), false, 10);
        assert_eq!(level.major_increases, 1);
        assert_eq!(level.attribute_tallies, [2, 0, 0, 0, 0, 1, 0, 0]);
        // An ungoverned skill tallies nothing; an out-of-range index is ignored.
        level.record_rank_up(None, true, 10);
        level.record_rank_up(Some(9), false, 10);
        assert_eq!(level.major_increases, 2);
        assert_eq!(level.attribute_tallies.iter().sum::<u16>(), 3);
    }

    /// OSL-LVL-003 / V13: the tenth major increase is in the tallies it freezes, a rank-up after it starts the
    /// next level's, and a second ten make a second pending level with its own tallies (OSL-LVL-005).
    #[test]
    fn the_tenth_major_increase_freezes_its_tallies_into_a_pending_level() {
        let mut level = SkillUseLevel::default();
        let mut froze = Vec::new();
        for _ in 0..10 {
            froze.push(level.record_rank_up(Some(0), true, 10)); // Strength
        }
        assert_eq!(froze.iter().filter(|&&f| f).count(), 1);
        assert!(froze[9], "the tenth is the one that freezes");
        assert_eq!(level.pending.len(), 1);
        assert_eq!(level.pending[0].tallies[0], 10, "the tenth increase counts toward its attribute (V13)");
        assert_eq!(level.attribute_tallies, [0; 8], "fresh tallies after the freeze");
        // A minor rank-up of another attribute after the freeze belongs to the next level.
        level.record_rank_up(Some(3), false, 10);
        for _ in 0..10 {
            level.record_rank_up(Some(5), true, 10); // Endurance
        }
        assert_eq!(level.pending.len(), 2, "several levels may be pending");
        assert_eq!(level.pending[1].tallies[3], 1);
        assert_eq!(level.pending[1].tallies[5], 10);
        assert_eq!(level.pending[0].tallies[3], 0, "each level keeps its own tallies");
        // The offered bonuses read the frozen tallies: 10 gives +5, none +1.
        assert_eq!(level.pending[0].bonus(0, &crate::character::LevelingModel::OBLIVION), 5);
        assert_eq!(level.pending[0].bonus(7, &crate::character::LevelingModel::OBLIVION), 1);
    }
}
