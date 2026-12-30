//! The saved state of the ObScript commands that keep a value nothing else in the engine owns:
//! the player's fame and infamy, bounty, the per-faction "the player did this to them" flags, who has
//! talked to the player, and the flags a `Set...` command stores for its `Get...`.
//!
//! One resource, [`ObScriptLedger`], saved whole (`FORMAT_MAJOR` 112; 143 dropped the unread `forms` column, #7309): every field is plain data keyed
//! by FormIDs, so no entity ids or interned strings ride in a save.
//!
//! What each part is (the CS / GECK pages):
//! * **Fame / infamy / bounty** — *GetPCFame* "the current fame value for the player character. Only
//!   the player character has fame or infamy values"; *ModPCFame*; *GetCrimeGold* / *SetCrimeGold* /
//!   *ModCrimeGold* "the current crime gold on an actor ... the current fine that an actor owes for
//!   crimes committed".
//! * **Faction flags** — *SetPCFactionMurder* / *Steal* / *Attack*: "the flag is set automatically
//!   whenever the player murders a member of that faction ... You can also set this flag manually";
//!   *SetPCExpelled*: "expels the player from the specified faction, and sets the expelled flag";
//!   *SetPCEnemyOfFaction* / *ClearFactionPlayerEnemyFlag*: the enemy flag a major crime sets on a
//!   crime-tracking faction.
//! * **Talked to the player** — *GetTalkedToPC*: "1 if the NPC has ever spoken to the player"; the
//!   dialogue selection notes the speaker.
//! * **Known dialogue topics** — *AddTopic*: "adds a topic to the Player's list of known topics.
//!   Only topics in this list can appear in an NPC's topic list during dialogue" (CS *AddTopic*).
//!   Oblivion's opening menu is that list (#7844): the command and a spoken INFO's `NAME` "Add
//!   Topics" row both add to it, and the dialogue topic walk reads it.
//!
//! A command whose value nothing in the engine would read back is not stored here: it declines
//! (*ModDisposition*, *SetQuestObject*, *SetItemValue* — no disposition
//! adjustment ledger, quest-item marker or barter value consumes one) rather than report a no-op as done.
//! The `Set...` values kept here are only the ones a getter or a system reads back (`obscript_more`'s
//! `no_reader` lists the commands that decline instead); no form-valued column exists, since none of
//! the form-taking `Set...` commands has a reader (#7309).

use std::collections::{BTreeMap, BTreeSet};

use byroredux_core::ecs::{Resource, World};

/// A per-faction flag of what the player did to (or was done by) a faction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "save", derive(serde::Serialize, serde::Deserialize))]
pub enum FactionFlag {
    Murder,
    Steal,
    Attack,
    Expelled,
    /// The enemy flag a major crime against a crime-tracking faction sets.
    Enemy,
}

/// A jail sentence the player is serving: where they leave by and how long it runs.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "save", derive(serde::Serialize, serde::Deserialize))]
pub struct JailSentence {
    /// The exterior `PrisonMarker` reference the player is released at.
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id"))]
    pub exit_marker: u32,
    /// The sentence, in days (`bounty / iCrimeDaysInPrisonMod`).
    pub days: f32,
}

/// See the module docs.
#[derive(Debug, Default, Clone, PartialEq)]
#[cfg_attr(feature = "save", derive(serde::Serialize, serde::Deserialize))]
pub struct ObScriptLedger {
    pub fame: f32,
    pub infamy: f32,
    /// The player's bounty (crime gold).
    pub crime_gold: i32,
    /// "The total value of stolen goods that the player has sold."
    pub amount_sold_stolen: i32,
    #[cfg_attr(feature = "save", serde(with = "stable_faction_flags"))]
    faction_flags: BTreeSet<(FactionFlag, u32)>,
    /// Actors that have spoken to the player (`GetTalkedToPC`).
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::vec"))]
    talked_to_player: BTreeSet<u32>,
    /// The player's known dialogue topics (Oblivion's topic list, #7844), by topic reference.
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::vec"))]
    known_topics: BTreeSet<u32>,
    /// `Set...` commands' values for their getters, keyed by `(command id, subject reference)`; a
    /// global one uses subject `0`.
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::map"))]
    values: BTreeMap<(u16, u32), f32>,
    /// Per `(holder reference, weapon base)` condition percent (`ModWeaponHealthPerc`,
    /// `AddItemHealthPercent`).
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::map"))]
    weapon_condition: BTreeMap<(u32, u32), f32>,
    /// The last actor each actor hit (`GetOwnerLastTarget`), by reference.
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::map_forms"))]
    last_targets: BTreeMap<u32, u32>,
    /// The numeric faction reactions scripts set (`SetFactionReaction`, `ModFactionReaction`), by
    /// `(faction, other faction)`.
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::map"))]
    reactions: BTreeMap<(u32, u32), f32>,
    /// The player's tagged skills: slot (0..=2, and 3 once the Tag! perk adds one) to the skill's actor-value code.
    tag_skills: BTreeMap<u8, u8>,
    /// What the player holds that was stolen, by base form: counted when a witnessed theft
    /// is charged, taken back by `PayFine` / `GoToJail`. A count, not a per-stack mark, so
    /// confiscation takes no more than the player still holds of the item.
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::map"))]
    stolen_goods: BTreeMap<u32, u32>,
    /// The sentence being served, if the player is in jail.
    pub jail: Option<JailSentence>,
    /// Friendly hits taken, by `(victim, attacker)` reference (`GetFriendHit`).
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::map"))]
    friend_hits: BTreeMap<(u32, u32), u32>,
}

impl Resource for ObScriptLedger {}

impl ObScriptLedger {
    pub fn flag(&self, flag: FactionFlag, faction: u32) -> bool {
        self.faction_flags.contains(&(flag, faction))
    }

    pub fn set_flag(&mut self, flag: FactionFlag, faction: u32, on: bool) {
        if on {
            self.faction_flags.insert((flag, faction));
        } else {
            self.faction_flags.remove(&(flag, faction));
        }
    }

    /// Whether the player is flagged `flag` with any of `factions`.
    pub fn flagged_with_any(&self, flag: FactionFlag, factions: &[u32]) -> bool {
        factions.iter().any(|&faction| self.flag(flag, faction))
    }

    pub fn talked_to_player(&self, actor: u32) -> bool {
        self.talked_to_player.contains(&actor)
    }

    pub fn note_talked_to_player(&mut self, actor: u32) {
        self.talked_to_player.insert(actor);
    }

    /// Whether the player knows dialogue topic `topic` (Oblivion's known-topics list, #7844).
    pub fn knows_topic(&self, topic: u32) -> bool {
        self.known_topics.contains(&topic)
    }

    /// Add `topic` to the player's known-topics list (#7844): an `AddTopic` script call or a
    /// spoken INFO's `NAME` "Add Topics" row.
    pub fn add_known_topic(&mut self, topic: u32) {
        self.known_topics.insert(topic);
    }

    /// Note that the player took `count` of `item` by theft.
    pub fn note_stolen(&mut self, item: u32, count: u32) {
        let held = self.stolen_goods.entry(item).or_default();
        *held = held.saturating_add(count);
    }

    /// The stolen goods on record: `(base form, count)`.
    pub fn stolen_goods(&self) -> Vec<(u32, u32)> {
        self.stolen_goods.iter().map(|(&item, &count)| (item, count)).collect()
    }

    /// Set how much of `item` is still held stolen after a confiscation; 0 erases it from the record.
    pub fn set_stolen(&mut self, item: u32, count: u32) {
        if count == 0 {
            self.stolen_goods.remove(&item);
        } else {
            self.stolen_goods.insert(item, count);
        }
    }

    /// `ModCrimeGold`: saturating, so mod-supplied bytecode cannot wrap the bounty negative.
    pub fn mod_crime_gold(&mut self, delta: i32) {
        self.crime_gold = self.crime_gold.saturating_add(delta);
    }

    pub fn value(&self, key: u16, subject: u32) -> Option<f32> {
        self.values.get(&(key, subject)).copied()
    }

    /// Every subject a `Set...` command stored a value for under `key`, with the value.
    pub fn values_of(&self, key: u16) -> Vec<(u32, f32)> {
        self.values.range((key, 0)..=(key, u32::MAX)).map(|(&(_, subject), &value)| (subject, value)).collect()
    }

    pub fn set_value(&mut self, key: u16, subject: u32, value: f32) {
        self.values.insert((key, subject), value);
    }

    /// The condition percent of `weapon` held by `holder`; 100 when no script changed it.
    pub fn weapon_condition(&self, holder: u32, weapon: u32) -> f32 {
        self.weapon_condition.get(&(holder, weapon)).copied().unwrap_or(100.0)
    }

    /// Note that `attacker` struck `victim`.
    pub fn note_hit(&mut self, attacker: u32, victim: u32) {
        self.last_targets.insert(attacker, victim);
    }

    /// The last actor `attacker` struck.
    pub fn last_target(&self, attacker: u32) -> Option<u32> {
        self.last_targets.get(&attacker).copied()
    }

    /// The numeric reaction `faction` has toward `other` that scripts set; 0 when none did.
    pub fn reaction(&self, faction: u32, other: u32) -> f32 {
        self.reactions.get(&(faction, other)).copied().unwrap_or(0.0)
    }

    /// A scripted override, including an explicitly set zero.
    pub fn reaction_override(&self, faction: u32, other: u32) -> Option<f32> {
        self.reactions.get(&(faction, other)).copied()
    }

    pub fn set_reaction(&mut self, faction: u32, other: u32, value: f32) {
        self.reactions.insert((faction, other), value);
    }

    pub fn set_tag_skill(&mut self, slot: u8, skill: u8) -> Option<u8> {
        self.tag_skills.insert(slot, skill)
    }

    /// The tagged skills, in slot order.
    pub fn tag_skills(&self) -> impl Iterator<Item = u8> + '_ {
        self.tag_skills.values().copied()
    }

    pub fn is_tag_skill(&self, skill: u8) -> bool {
        self.tag_skills.values().any(|&tagged| tagged == skill)
    }

    pub fn note_friend_hit(&mut self, victim: u32, attacker: u32) {
        *self.friend_hits.entry((victim, attacker)).or_default() += 1;
    }

    pub fn friend_hits(&self, victim: u32, attacker: u32) -> u32 {
        self.friend_hits.get(&(victim, attacker)).copied().unwrap_or(0)
    }

    /// Whether any faction carries `flag`.
    pub fn any_flag(&self, flag: FactionFlag) -> bool {
        self.faction_flags.iter().any(|&(kind, _)| kind == flag)
    }

    pub fn set_weapon_condition(&mut self, holder: u32, weapon: u32, percent: f32) {
        self.weapon_condition.insert((holder, weapon), percent.clamp(0.0, 100.0));
    }
}

/// Record the condition `holder`'s `item` arrived in, as `AddItemHealthPercent` writes it: a
/// fraction, stored as a percent and clamped to full. The command and the crafting transaction
/// share it.
pub fn record_item_health(world: &World, holder: u32, item: u32, fraction: f32) {
    if let Some(mut ledger) = world.try_resource_mut::<ObScriptLedger>() {
        ledger.set_weapon_condition(holder, item, fraction * 100.0);
    }
}

/// This subsystem's resource.
pub fn install(world: &mut World) {
    world.init_resource::<ObScriptLedger>();
}

/// This subsystem's saved column. Called by the binary's `build_save_registry` in its row order.
#[cfg(feature = "save")]
pub fn register_saved(registry: &mut byroredux_save::SaveRegistry) {
    registry.register_resource::<ObScriptLedger>("ObScriptLedger");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_values_and_talkers_round_trip_through_their_accessors() {
        let mut ledger = ObScriptLedger::default();
        ledger.set_flag(FactionFlag::Murder, 0x10, true);
        assert!(ledger.flag(FactionFlag::Murder, 0x10) && !ledger.flag(FactionFlag::Steal, 0x10));
        assert!(ledger.flagged_with_any(FactionFlag::Murder, &[0x11, 0x10]));
        ledger.set_flag(FactionFlag::Murder, 0x10, false);
        assert!(!ledger.flag(FactionFlag::Murder, 0x10));
        assert!(!ledger.talked_to_player(0x20));
        ledger.note_talked_to_player(0x20);
        assert!(ledger.talked_to_player(0x20));
        ledger.set_value(0x10d3, 0x40, 1.0);
        assert_eq!((ledger.value(0x10d3, 0x40), ledger.value(0x10d3, 0x41)), (Some(1.0), None));
        assert!(!ledger.knows_topic(0x70));
        ledger.add_known_topic(0x70);
        assert!(ledger.knows_topic(0x70));
        ledger.set_weapon_condition(0x50, 0x60, 150.0);
        assert_eq!(ledger.weapon_condition(0x50, 0x60), 100.0, "clamped");
        assert_eq!(ledger.weapon_condition(0x50, 0x61), 100.0, "untouched weapons are whole");
    }

    /// Every pair-keyed ledger map holding an entry still makes a JSON save:
    /// VCG02's stage-10 `SetAlly` put the first row in one, and the derived
    /// object form failed every quicksave after it ("key must be a string").
    #[cfg(feature = "save")]
    #[test]
    fn a_populated_ledger_survives_a_json_save() {
        let mut ledger = ObScriptLedger::default();
        ledger.set_value(0x1151, 0x14, 1.0);
        ledger.set_weapon_condition(0x14, 0x0008_ED0B, 40.0);
        ledger.set_reaction(0x0010_4C5F, 0x0001_B2A4, 1.0);
        ledger.note_friend_hit(0x0010_4E85, 0x14);
        ledger.note_stolen(0x5678, 7);
        ledger.add_known_topic(0x0000_00C8);
        ledger.jail = Some(JailSentence { exit_marker: 0x0003_8D6A, days: 2.5 });
        let json = serde_json::to_value(&ledger).expect("a populated ledger serializes");
        assert_eq!(serde_json::from_value::<ObScriptLedger>(json).unwrap(), ledger);
    }
}

/// The faction flags saved with each faction as its stable identity (LMC-SAV-002..004); a flag on an absent plugin's
/// faction is dropped.
#[cfg(feature = "save")]
mod stable_faction_flags {
    use std::collections::BTreeSet;

    use byroredux_core::stable_form_id::SavedForm;
    use serde::{Deserialize, Serialize};

    use super::FactionFlag;

    pub fn serialize<S: serde::Serializer>(flags: &BTreeSet<(FactionFlag, u32)>, ser: S) -> Result<S::Ok, S::Error> {
        flags.iter().map(|&(flag, faction)| (flag, SavedForm::save(faction))).collect::<Vec<_>>().serialize(ser)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(de: D) -> Result<BTreeSet<(FactionFlag, u32)>, D::Error> {
        Ok(Vec::<(FactionFlag, SavedForm)>::deserialize(de)?
            .into_iter()
            .filter_map(|(flag, faction)| Some((flag, faction.load()?)))
            .collect())
    }
}
