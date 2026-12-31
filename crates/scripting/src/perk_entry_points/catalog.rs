//! The perk hook catalog (docs/prd/perk-entry-points.md §3.1, PERK-HOOK-001): every entry-point index of every
//! in-scope dialect, with its state, where the engine composes it (or why not) and the subjects of its
//! condition tabs. Data, not logic — `perk.hooks` prints it and a test holds it to the code:
//!
//! * every hook constant in [`super::fnv`], [`super::skyrim`] and [`super::fo4`] has a row at its index;
//! * every **Consumed** row names a `path::function` whose source calls a composer
//!   (`compose_*`, or [`super::has_concentrated_fire`], the flag form of one).
//!
//! **Sources.** Names and, for Fallout 3 / New Vegas, the tab subjects are xEdit's `wbPERKEntryPoints`
//! (`wbDefinitionsFNV.pas`, the `epc*` class of each hook; FO3 shares indices 0-36, §3.4). Skyrim's and Fallout 4's names
//! are each game's `wbEntryPointsEnum` (`wbDefinitionsTES5.pas`, `wbDefinitionsFO4.pas`); xEdit gives no subjects for
//! their tabs. Skyrim's subjects are the "Condition Types" column of UESP *Skyrim Mod:Mod File Format/PERK*, which
//! omits hooks 12 and 91 (left `None`). Fallout 4's are `None` until PERK-SUB-001's Phase 4 rows source them.
//! *Inert* rows cite the GECK *Entry Point* page ("Not Implemented", PERK-HOOK-002) and the CK
//! *Perk Entry Point* page ("Not Used", PERK-HOOK-011).
//!
//! **Unclassified.** A hook whose calculation this catalog has not yet been checked against is
//! `Pending { id: UNCLASSIFIED }`: it is not claimed Blocked (that names an owning milestone, PERK-NG-002)
//! until the Phase 0 census draft (#6651) establishes it, and not claimed Consumed (no call site composes it).

use byroredux_core::character::PerkEntryPointDialect;

/// The §3.1 state of one hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookState {
    /// A calculation in the engine composes the hook; `site` is `path::function` of the caller.
    Consumed { site: &'static str },
    /// In scope; the composition call is not yet made (`id` is the requirement that makes it).
    Pending { id: &'static str },
    /// The calculation does not exist and building it belongs to another milestone.
    Blocked { system: &'static str, owner: &'static str },
    /// The original engine does not run the hook.
    Inert { source: &'static str },
}

impl HookState {
    /// The state's name, as `perk.hooks [state]` filters on it.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Consumed { .. } => "consumed",
            Self::Pending { .. } => "pending",
            Self::Blocked { .. } => "blocked",
            Self::Inert { .. } => "inert",
        }
    }

    /// The §3.1 "Reported as" text.
    pub fn report(&self) -> String {
        match self {
            Self::Consumed { site } => format!("consumed: {site}"),
            Self::Pending { id } => format!("pending: {id}"),
            Self::Blocked { system, owner } => format!("blocked: {system}, {owner}"),
            Self::Inert { source } => format!("inert: {source}"),
        }
    }
}

/// One row of the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hook {
    pub index: u8,
    /// The xEdit name.
    pub name: &'static str,
    pub state: HookState,
    /// The subject of each condition tab above 0 (tab 0 is always the perk owner); `None` where no source has
    /// been checked in yet.
    pub subjects: Option<&'static [&'static str]>,
}

/// The `Pending` id of a hook the catalog has not yet been checked against (see the module docs).
pub const UNCLASSIFIED: &str = "PERK-HOOK-001: not yet classified (Phase 0 catalog draft, #6651)";

/// The catalog of one dialect; empty for a game with none.
pub fn hooks(dialect: PerkEntryPointDialect) -> &'static [Hook] {
    match dialect {
        PerkEntryPointDialect::Fallout3NV => FALLOUT3_NV_HOOKS,
        PerkEntryPointDialect::Skyrim => SKYRIM_HOOKS,
        PerkEntryPointDialect::Fallout4 => FALLOUT4_HOOKS,
        PerkEntryPointDialect::None => &[],
    }
}

/// One hook of a dialect.
pub fn hook(dialect: PerkEntryPointDialect, index: u8) -> Option<&'static Hook> {
    hooks(dialect).get(usize::from(index)).filter(|hook| hook.index == index)
}

// Generated once from xEdit `wbPERKEntryPoints` (FNV) and `wbEntryPointsEnum` (TES5); states are the PRD's.
pub(super) const FALLOUT3_NV_HOOKS: &[Hook] = &[
    Hook { index: 0, name: "Calculate Weapon Damage", state: HookState::Consumed { site: "byroredux/src/combat/damage.rs::attack_damage_against" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 1, name: "Calculate My Critical Hit Chance", state: HookState::Consumed { site: "byroredux/src/combat/critical.rs::critical_hit_chance" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 2, name: "Calculate My Critical Hit Damage", state: HookState::Consumed { site: "byroredux/src/combat/common.rs::sneak_strike" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 3, name: "Calculate Weapon Attack AP Cost", state: HookState::Pending { id: "PERK-HOOK-005" }, subjects: Some(&["Weapon"]) },
    Hook { index: 4, name: "Calculate Mine Explode Chance", state: HookState::Consumed { site: "byroredux/src/systems/mines.rs::mine_system" }, subjects: Some(&["Item"]) },
    Hook { index: 5, name: "Adjust Range Penalty", state: HookState::Inert { source: "GECK Entry Point: \"Not Implemented\"" }, subjects: Some(&["Weapon"]) },
    // The GECK *Entry Point* page: "Run when the player's limbs are damaged by something". The engine has no
    // incoming-limb path, so the calculation does not exist; PERK-NG-002 hands it to the VATS PRD (VATS-PERK-006,
    // tracked by #6649), which composes it through the limb path of VATS-LIMB-004 / -007.
    Hook { index: 6, name: "Adjust Limb Damage", state: HookState::Blocked { system: "the player's incoming limb damage", owner: "VATS-PERK-006 (#6649)" }, subjects: Some(&["Attacker", "Attacker Weapon"]) },
    Hook { index: 7, name: "Calculate Weapon Range", state: HookState::Inert { source: "GECK Entry Point: \"Not Implemented\"" }, subjects: Some(&["Weapon"]) },
    // §10 Q6: composed on FO3 and FNV alike (the GECK's "Broken as of 1.1.0035 patch" is the shipped game's, not a
    // rule to reproduce), an engine-behaviour fix of builtin-fixes.md §2 with id `perk.fo3-calculate-to-hit-chance`
    // (games FO3, kind engine, source the GECK *Entry Point* note, test `vats_hit_chance_composes_the_to_hit_perks`).
    // The builtin-fixes catalog is not built, so this comment is the citation until it exists.
    Hook { index: 8, name: "Calculate To Hit Chance", state: HookState::Consumed { site: "byroredux/src/systems/vats.rs::perk_hit_chance" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 9, name: "Adjust Experience Points", state: HookState::Consumed { site: "byroredux/src/combat/experience.rs::award_kill_experience" }, subjects: Some(&[]) },
    Hook { index: 10, name: "Adjust Gained Skill Points", state: HookState::Consumed { site: "byroredux/src/combat/experience.rs::grant_experience" }, subjects: Some(&[]) },
    Hook { index: 11, name: "Adjust Book Skill Points", state: HookState::Consumed { site: "byroredux/src/inventory/actions.rs::consume_item" }, subjects: Some(&[]) },
    Hook { index: 12, name: "Modify Recovered Health", state: HookState::Blocked { system: "the natural healing rate", owner: "#8151" }, subjects: Some(&[]) },
    Hook { index: 13, name: "Calculate Inventory AP Cost", state: HookState::Inert { source: "GECK Entry Point: \"Not Implemented\"" }, subjects: Some(&[]) },
    Hook { index: 14, name: "Get Disposition", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Target"]) },
    Hook { index: 15, name: "Get Should Attack", state: HookState::Inert { source: "GECK Entry Point: \"Not Implemented\"" }, subjects: Some(&["Attacker"]) },
    Hook { index: 16, name: "Get Should Assist", state: HookState::Inert { source: "GECK Entry Point: \"Not Implemented\"" }, subjects: Some(&["Attacker", "Attackee"]) },
    Hook { index: 17, name: "Calculate Buy Price", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Item"]) },
    Hook { index: 18, name: "Get Bad Karma", state: HookState::Inert { source: "GECK Entry Point: \"Not Implemented\"" }, subjects: Some(&[]) },
    Hook { index: 19, name: "Get Good Karma", state: HookState::Inert { source: "GECK Entry Point: \"Not Implemented\"" }, subjects: Some(&[]) },
    Hook { index: 20, name: "Ignore Locked Terminal", state: HookState::Consumed { site: "byroredux/src/lockpick.rs::bypass_of" }, subjects: Some(&[]) },
    Hook { index: 21, name: "Add Leveled List On Death", state: HookState::Consumed { site: "byroredux/src/combat/death.rs::add_death_leveled_lists" }, subjects: Some(&["Target"]) },
    Hook { index: 22, name: "Get Max Carry Weight", state: HookState::Consumed { site: "byroredux/src/encumbrance.rs::encumbrance_system" }, subjects: Some(&[]) },
    Hook { index: 23, name: "Modify Addiction Chance", state: HookState::Consumed { site: "byroredux/src/inventory/actions.rs::roll_addiction" }, subjects: Some(&[]) },
    Hook { index: 24, name: "Modify Addiction Duration", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 25, name: "Modify Positive Chem Duration", state: HookState::Consumed { site: "byroredux/src/inventory/actions.rs::consume_item" }, subjects: Some(&[]) },
    Hook { index: 26, name: "Adjust Drinking Radiation", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 27, name: "Activate", state: HookState::Consumed { site: "byroredux/src/perk_activate.rs::compose_player_activation" }, subjects: Some(&["Target"]) },
    Hook { index: 28, name: "Mysterious Stranger", state: HookState::Consumed { site: "byroredux/src/systems/vats.rs::roll_vats_helper" }, subjects: Some(&[]) },
    Hook { index: 29, name: "Has Paralyzing Palm", state: HookState::Consumed { site: "byroredux/src/systems/vats.rs::roll_paralyzing_palm" }, subjects: Some(&[]) },
    Hook { index: 30, name: "Hacking Science Bonus", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 31, name: "Ignore Running During Detection", state: HookState::Consumed { site: "byroredux/src/detection/tick.rs::player_inputs" }, subjects: Some(&[]) },
    Hook { index: 32, name: "Ignore Broken Lock", state: HookState::Consumed { site: "byroredux/src/lockpick.rs::bypass_of" }, subjects: Some(&[]) },
    Hook { index: 33, name: "Has Concentrated Fire", state: HookState::Consumed { site: "byroredux/src/systems/vats.rs::vats_queue_part" }, subjects: Some(&[]) },
    Hook { index: 34, name: "Calculate Gun Spread", state: HookState::Consumed { site: "byroredux/src/combat/weapon_handling.rs::gun_spread_radians" }, subjects: Some(&["Weapon"]) },
    Hook { index: 35, name: "Player Kill AP Reward", state: HookState::Consumed { site: "byroredux/src/systems/vats.rs::vats_sequence_end_system" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 36, name: "Modify Enemy Critical Hit Chance", state: HookState::Consumed { site: "byroredux/src/combat/critical.rs::critical_hit_chance" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 37, name: "Reload Speed", state: HookState::Consumed { site: "byroredux/src/combat/weapon_handling.rs::reload_seconds" }, subjects: Some(&["Weapon"]) },
    Hook { index: 38, name: "Equip Speed", state: HookState::Consumed { site: "byroredux/src/combat/weapon_handling.rs::equip_seconds" }, subjects: Some(&["Weapon"]) },
    Hook { index: 39, name: "Action Point Regen", state: HookState::Consumed { site: "byroredux/src/systems/vats.rs::pool_regen_tick_system" }, subjects: Some(&["Weapon"]) },
    Hook { index: 40, name: "Action Point Cost", state: HookState::Consumed { site: "byroredux/src/systems/vats.rs::resolve_weapon" }, subjects: Some(&["Weapon"]) },
    Hook { index: 41, name: "Miss Fortune", state: HookState::Consumed { site: "byroredux/src/systems/vats.rs::roll_vats_helper" }, subjects: Some(&[]) },
    Hook { index: 42, name: "Modify Run Speed", state: HookState::Consumed { site: "byroredux/src/systems/character.rs::character_controller_system" }, subjects: Some(&[]) },
    Hook { index: 43, name: "Modify Attack Speed", state: HookState::Consumed { site: "byroredux/src/combat/input.rs::attack_cooldown_seconds" }, subjects: Some(&["Weapon"]) },
    Hook { index: 44, name: "Modify Radiation Consumed", state: HookState::Consumed { site: "byroredux/src/inventory/actions.rs::consume_item" }, subjects: Some(&[]) },
    Hook { index: 45, name: "Has Pip Hacker", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 46, name: "Has Meltdown", state: HookState::Consumed { site: "byroredux/src/combat/damage.rs::trigger_meltdown" }, subjects: Some(&[]) },
    Hook { index: 47, name: "See Enemy Health", state: HookState::Consumed { site: "byroredux/src/hud.rs::target_health" }, subjects: Some(&[]) },
    Hook { index: 48, name: "Has Jury Rigging", state: HookState::Consumed { site: "byroredux/src/item_condition.rs::field_repair" }, subjects: Some(&[]) },
    Hook { index: 49, name: "Modify Threat Range", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Weapon"]) },
    Hook { index: 50, name: "Modify Thread", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Weapon"]) },
    Hook { index: 51, name: "Has Fast Travel Always", state: HookState::Blocked { system: "fast travel", owner: "#8150" }, subjects: Some(&[]) },
    Hook { index: 52, name: "Knockdown Chance", state: HookState::Consumed { site: "byroredux/src/combat/critical.rs::roll_knockdown" }, subjects: Some(&["Weapon"]) },
    Hook { index: 53, name: "Modify Weapon Strength Req", state: HookState::Consumed { site: "byroredux/src/combat/weapon_handling.rs::gun_spread_radians" }, subjects: Some(&["Weapon"]) },
    Hook { index: 54, name: "Modify Aiming Move Speed", state: HookState::Consumed { site: "byroredux/src/systems/character.rs::character_controller_system" }, subjects: Some(&["Weapon"]) },
    Hook { index: 55, name: "Modify Light Items", state: HookState::Consumed { site: "byroredux/src/encumbrance.rs::encumbrance_system" }, subjects: Some(&[]) },
    Hook { index: 56, name: "Modify Damage Threshold (defender)", state: HookState::Consumed { site: "byroredux/src/combat/defense.rs::apply_damage_threshold" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 57, name: "Modify Chance for Ammo Item", state: HookState::Consumed { site: "byroredux/src/ammo_recovery.rs::recover_spent_casing" }, subjects: Some(&["Weapon"]) },
    Hook { index: 58, name: "Modify Damage Threshold (attacker)", state: HookState::Consumed { site: "byroredux/src/combat/defense.rs::apply_damage_threshold" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 59, name: "Modify Throwing Velocity", state: HookState::Consumed { site: "byroredux/src/combat/throwing.rs::throw_player_weapon" }, subjects: Some(&["Weapon"]) },
    Hook { index: 60, name: "Chance for Item on Fire", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Weapon"]) },
    Hook { index: 61, name: "Has Unarmed Forward Power Attack", state: HookState::Consumed { site: "byroredux/src/combat/input.rs::unarmed_special_move" }, subjects: Some(&[]) },
    Hook { index: 62, name: "Has Unarmed Back Power Attack", state: HookState::Consumed { site: "byroredux/src/combat/input.rs::unarmed_special_move" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 63, name: "Has Unarmed Crouched Power Attack", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 64, name: "Has Unarmed Counter Attack", state: HookState::Consumed { site: "byroredux/src/combat/input.rs::unarmed_special_move" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 65, name: "Has Unarmed Left Power Attack", state: HookState::Consumed { site: "byroredux/src/combat/input.rs::unarmed_special_move" }, subjects: Some(&[]) },
    Hook { index: 66, name: "Has Unarmed Right Power Attack", state: HookState::Consumed { site: "byroredux/src/combat/input.rs::unarmed_special_move" }, subjects: Some(&[]) },
    Hook { index: 67, name: "VATS HelperChance", state: HookState::Consumed { site: "byroredux/src/systems/vats.rs::roll_vats_helper" }, subjects: Some(&[]) },
    Hook { index: 68, name: "Modify Item Damage", state: HookState::Consumed { site: "byroredux/src/item_condition.rs::wear_equipped_weapon" }, subjects: Some(&[]) },
    Hook { index: 69, name: "Has Improved Detection", state: HookState::Blocked { system: "enemy markers on the compass", owner: "#8152" }, subjects: Some(&[]) },
    Hook { index: 70, name: "Has Improved Spotting", state: HookState::Blocked { system: "hostile-target highlighting", owner: "#8152" }, subjects: Some(&[]) },
    Hook { index: 71, name: "Has Improved Item Detection", state: HookState::Blocked { system: "item highlighting", owner: "#8152" }, subjects: Some(&[]) },
    Hook { index: 72, name: "Adjust Explosion Radius", state: HookState::Consumed { site: "byroredux/src/systems/projectiles.rs::detonate_projectile" }, subjects: Some(&["Weapon"]) },
    Hook { index: 73, name: "Reserved", state: HookState::Inert { source: "xEdit wbPERKEntryPoints names it 'Reserved'" }, subjects: Some(&["Weapon"]) },
];

pub(super) const SKYRIM_HOOKS: &[Hook] = &[
    Hook { index: 0, name: "Calculate Weapon Damage", state: HookState::Consumed { site: "byroredux/src/combat/damage.rs::attack_damage_against" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 1, name: "Calculate My Critical Hit Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 2, name: "Calculate My Critical Hit Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 3, name: "Calculate Mine Explode Chance", state: HookState::Inert { source: "CK Perk Entry Point: \"Not Used\"" }, subjects: Some(&["Item"]) },
    Hook { index: 4, name: "Adjust Limb Damage", state: HookState::Inert { source: "CK Perk Entry Point: \"Not Used\"" }, subjects: Some(&["Attacker", "Attacker Weapon"]) },
    Hook { index: 5, name: "Adjust Book Skill Points", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 6, name: "Mod Recovered Health", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 7, name: "Get Should Attack", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Attacker"]) },
    Hook { index: 8, name: "Mod Buy Prices", state: HookState::Consumed { site: "byroredux/src/barter.rs::price_terms" }, subjects: Some(&["Target"]) },
    Hook { index: 9, name: "Add Leveled List On Death", state: HookState::Consumed { site: "byroredux/src/combat/death.rs::add_death_leveled_lists" }, subjects: Some(&["Target"]) },
    Hook { index: 10, name: "Get Max Carry Weight", state: HookState::Consumed { site: "byroredux/src/encumbrance.rs::encumbrance_system" }, subjects: Some(&[]) },
    Hook { index: 11, name: "Mod Addiction Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 12, name: "Mod Addiction Duration", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 13, name: "Mod Positive Chem Duration", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    // Tab 1 is the activated reference: UESP *Skyrim Mod:Mod File Format/PERK*, "Perk Owner (0) and Target (1)".
    Hook { index: 14, name: "Activate", state: HookState::Consumed { site: "byroredux/src/perk_activate.rs::compose_player_activation" }, subjects: Some(&["Target"]) },
    Hook { index: 15, name: "Ignore Running During Detection", state: HookState::Consumed { site: "byroredux/src/detection/tick.rs::player_inputs" }, subjects: Some(&[]) },
    Hook { index: 16, name: "Ignore Broken Lock", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 17, name: "Mod Enemy Critical Hit Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Weapon", "Target"]) },
    // M65 (SNK-PERK-005): `SkyrimSE.exe` `0x1407f1b69` runs it with the weapon and the target.
    Hook { index: 18, name: "Mod Sneak Attack Mult", state: HookState::Consumed { site: "byroredux/src/combat/common.rs::sneak_strike" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 19, name: "Mod Max Placeable Mines", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 20, name: "Mod Bow Zoom", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Weapon"]) },
    Hook { index: 21, name: "Mod Recover Arrow Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 22, name: "Mod Skill Use", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 23, name: "Mod Telekinesis Distance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 24, name: "Mod Telekinesis Damage Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 25, name: "Mod Telekinesis Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Target"]) },
    Hook { index: 26, name: "Mod Bashing Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Target"]) },
    Hook { index: 27, name: "Mod Power Attack Stamina", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Weapon"]) },
    Hook { index: 28, name: "Mod Power Attack Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 29, name: "Mod Spell Magnitude", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Spell", "Target"]) },
    Hook { index: 30, name: "Mod Spell Duration", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Spell", "Target"]) },
    Hook { index: 31, name: "Mod Secondary Value Weight", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Spell", "Target"]) },
    Hook { index: 32, name: "Mod Armor Weight", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Item"]) },
    Hook { index: 33, name: "Mod Incoming Stagger", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Attacker"]) },
    Hook { index: 34, name: "Mod Target Stagger", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Target"]) },
    Hook { index: 35, name: "Mod Attack Damage", state: HookState::Consumed { site: "byroredux/src/combat/damage.rs::attack_damage_against" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 36, name: "Mod Incoming Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Attacker", "Attacker Weapon"]) },
    Hook { index: 37, name: "Mod Target Damage Resistance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 38, name: "Mod Spell Cost", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Spell"]) },
    Hook { index: 39, name: "Mod Percent Blocked", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 40, name: "Mod Shield Deflect Arrow Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 41, name: "Mod Incoming Spell Magnitude", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Spell"]) },
    Hook { index: 42, name: "Mod Incoming Spell Duration", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Spell"]) },
    Hook { index: 43, name: "Mod Player Intimidation", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Target"]) },
    Hook { index: 44, name: "Mod Player Reputation", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 45, name: "Mod Favor Points", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Target"]) },
    Hook { index: 46, name: "Mod Bribe Amount", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Target"]) },
    // M65 (SNK-PERK-004): the detection formula runs 47, 48 and 57 on the detection target's perks, the detector
    // on tab 1 (`SkyrimSE.exe` `0x14041cd90`).
    Hook { index: 47, name: "Mod Detection Light", state: HookState::Consumed { site: "byroredux/src/detection/tick.rs::detection_perks" }, subjects: Some(&["Target"]) },
    Hook { index: 48, name: "Mod Detection Movement", state: HookState::Consumed { site: "byroredux/src/detection/tick.rs::detection_perks" }, subjects: Some(&["Target"]) },
    Hook { index: 49, name: "Mod Soul Gem Recharge", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Item"]) },
    Hook { index: 50, name: "Set Sweep Attack", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Weapon"]) },
    Hook { index: 51, name: "Apply Combat Hit Spell", state: HookState::Pending { id: "PERK-HOOK-009" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 52, name: "Apply Bashing Spell", state: HookState::Pending { id: "PERK-HOOK-009" }, subjects: Some(&["Target"]) },
    Hook { index: 53, name: "Apply Reanimate Spell", state: HookState::Pending { id: "PERK-HOOK-009" }, subjects: Some(&["Spell", "Target"]) },
    Hook { index: 54, name: "Set Boolean Graph Variable", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 55, name: "Mod Spell Casting Sound Event", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Spell"]) },
    Hook { index: 56, name: "Mod Pickpocket Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Target", "Item"]) },
    Hook { index: 57, name: "Mod Detection Sneak Skill", state: HookState::Consumed { site: "byroredux/src/detection/tick.rs::detection_perks" }, subjects: Some(&["Target"]) },
    Hook { index: 58, name: "Mod Falling Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 59, name: "Mod Lockpick Sweet Spot", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Locked Reference"]) },
    Hook { index: 60, name: "Mod Sell Prices", state: HookState::Consumed { site: "byroredux/src/barter.rs::price_terms" }, subjects: Some(&["Target"]) },
    Hook { index: 61, name: "Can Pickpocket Equipped Item", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Target", "Item"]) },
    Hook { index: 62, name: "Mod Lockpick Level Allowed", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 63, name: "Set Lockpick Starting Arc", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 64, name: "Set Progression Picking", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 65, name: "Make Lockpicks Unbreakable", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 66, name: "Mod Alchemy Effectiveness", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 67, name: "Apply Weapon Swing Spell", state: HookState::Pending { id: "PERK-HOOK-009" }, subjects: Some(&["Attacker", "Attacker Weapon"]) },
    Hook { index: 68, name: "Mod Commanded Actor Limit", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Spell"]) },
    Hook { index: 69, name: "Apply Sneaking Spell", state: HookState::Pending { id: "PERK-HOOK-009" }, subjects: Some(&[]) },
    Hook { index: 70, name: "Mod Player Magic Slowdown", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Spell"]) },
    Hook { index: 71, name: "Mod Ward Magicka Absorption Pct", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Spell"]) },
    Hook { index: 72, name: "Mod Initial Ingredient Effects Learned", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Spell"]) },
    Hook { index: 73, name: "Purify Alchemy Ingredients", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 74, name: "Filter Activation", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Target"]) },
    Hook { index: 75, name: "Can Dual Cast Spell", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Spell"]) },
    Hook { index: 76, name: "Mod Tempering Health", state: HookState::Consumed { site: "crates/scripting/src/tempering.rs::tempering_multiplier" }, subjects: Some(&["Item"]) },
    Hook { index: 77, name: "Mod Enchantment Power", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Enchantment", "Item"]) },
    Hook { index: 78, name: "Mod Soul Pct Captured to Weapon", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Target", "Item"]) },
    Hook { index: 79, name: "Mod Soul Gem Enchanting", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Enchantment", "Item"]) },
    Hook { index: 80, name: "Mod # Applied Enchantments Allowed", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 81, name: "Set Activate Label", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Target"]) },
    Hook { index: 82, name: "Mod Shout OK", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&[]) },
    Hook { index: 83, name: "Mod Poison Dose Count", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Weapon", "Spell"]) },
    Hook { index: 84, name: "Should Apply Placed Item", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Target", "Item"]) },
    Hook { index: 85, name: "Mod Armor Rating", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Item"]) },
    Hook { index: 86, name: "Mod Lockpicking Crime Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Locked Reference"]) },
    Hook { index: 87, name: "Mod Ingredients Harvested", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Item"]) },
    Hook { index: 88, name: "Mod Spell Range (Target Loc.)", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Spell"]) },
    Hook { index: 89, name: "Mod Potions Created", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Spell"]) },
    Hook { index: 90, name: "Mod Lockpicking Key Reward Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: Some(&["Locked Reference"]) },
    Hook { index: 91, name: "Allow Mount Actor", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
];

/// Fallout 4 (`wbEntryPointsEnum`, `wbDefinitionsFO4.pas`, 0-157; PERK-DIA-001). xEdit gives FO4 no subject table, so a
/// row lists its tab subjects only where the vanilla census settles them (PERK-SUB-001): on *Mod Weapon Attack Damage*
/// (35) tab 1 carries weapon-keyword `HasKeyword` conditions (Rifleman, Gunslinger, Heavy Gunner, ...) and tab 2 target
/// conditions (`GetIsSex`, `GetInFaction`, `GetIsID`, `GetDead`); *Add Leveled List On Death* (9) names its target in
/// the FO4 CK ("to the target upon death"); no vanilla entry authors a tab above 0 on *Set Max Carry Weight* (10),
/// which the engine composes with the perk owner alone. *Mod Exp* (22) has the owner alone too: of its 40 vanilla entries
/// (`Fallout4.esm`, `perk_entry_census`) 39 put every condition on tab 0 (`GetValue` on Intelligence,
/// `GetRandomPercent`, `HasMagicEffect`, `HasPerk`, and `GetGlobalValue` for the companion bonus), and the other, an
/// Idiot Savant rank 3 entry, puts an Intelligence and a roll test on tab 1; it multiplies by 1.0 and stays
/// Subject-gated. *Activate* (14) is consumed on the message-box page (PERK-HOOK-007) and *Mod Typed Weapon
/// Attack Damage* (93, damage-type scoped: `EPIsDamageType` on tab 2) waits on a damage-type model.
pub(super) const FALLOUT4_HOOKS: &[Hook] = &[
    Hook { index: 0, name: "Mod Breath Timer", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 1, name: "Mod My Critical Hit Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 2, name: "Mod My Critical Hit Damage Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 3, name: "Mod Mine Explode Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 4, name: "Mod Incoming Limb Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 5, name: "Mod Book Actor Value Bonus", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 6, name: "Mod Recovered Health", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 7, name: "Set Should Attack", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 8, name: "Mod Buy Prices", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 9, name: "Add Leveled List On Death", state: HookState::Consumed { site: "byroredux/src/combat/death.rs::add_death_leveled_lists" }, subjects: Some(&["Target"]) },
    Hook { index: 10, name: "Set Max Carry Weight", state: HookState::Consumed { site: "byroredux/src/encumbrance.rs::encumbrance_system" }, subjects: Some(&[]) },
    Hook { index: 11, name: "Mod Addiction Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 12, name: "Mod Addiction Duration", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 13, name: "Mod Positive Chem Duration", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 14, name: "Activate", state: HookState::Consumed { site: "byroredux/src/perk_activate.rs::compose_player_activation" }, subjects: Some(&["Target"]) },
    Hook { index: 15, name: "Ignore Running During Detection", state: HookState::Consumed { site: "byroredux/src/detection/tick.rs::player_inputs" }, subjects: None },
    Hook { index: 16, name: "Ignore Broken Lock", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 17, name: "Mod Enemy Critical Hit Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 18, name: "Mod Sneak Attack Mult", state: HookState::Consumed { site: "byroredux/src/combat/common.rs::sneak_strike" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 19, name: "Mod Max Placeable Mines", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 20, name: "Mod Bow Zoom", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 21, name: "Mod Recover Arrow Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 22, name: "Mod Exp", state: HookState::Consumed { site: "byroredux/src/combat/experience.rs::modified_experience" }, subjects: Some(&[]) },
    Hook { index: 23, name: "Mod Telekinesis Distance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 24, name: "Mod Telekinesis Damage Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 25, name: "Mod Telekinesis Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 26, name: "Mod Bashing Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 27, name: "Mod Power Attack Action Points", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 28, name: "Mod Power Attack Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 29, name: "Mod Spell Magnitude", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 30, name: "Mod Spell Duration", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 31, name: "Mod Secondary Value Weight", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 32, name: "Mod Armor Weight", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 33, name: "Mod Incoming Stagger", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 34, name: "Mod Target Stagger", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 35, name: "Mod Weapon Attack Damage", state: HookState::Consumed { site: "byroredux/src/combat/damage.rs::attack_damage_against" }, subjects: Some(&["Weapon", "Target"]) },
    Hook { index: 36, name: "Mod Incoming Weapon Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 37, name: "Mod Target Damage Resistance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 38, name: "Mod Spell Cost", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 39, name: "Mod Percent Blocked", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 40, name: "Mod Shield Deflect Arrow Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 41, name: "Mod Incoming Spell Magnitude", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 42, name: "Mod Incoming Spell Duration", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 43, name: "Mod Player Intimidation", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 44, name: "Mod Ricochet Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 45, name: "Mod Ricochet Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 46, name: "Mod Bribe Amount", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    // M65 (#6996): `Fallout4.exe` runs 47, 48 and 57 on the detection target's perks, the detector on tab 1.
    Hook { index: 47, name: "Mod Detection Light", state: HookState::Consumed { site: "byroredux/src/detection/tick.rs::detection_perks" }, subjects: Some(&["Target"]) },
    Hook { index: 48, name: "Mod Detection Movement", state: HookState::Consumed { site: "byroredux/src/detection/tick.rs::detection_perks" }, subjects: Some(&["Target"]) },
    Hook { index: 49, name: "Mod Scrap Reward Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 50, name: "Set Sweep Attack", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 51, name: "Apply Combat Hit Spell", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 52, name: "Apply Bashing Spell", state: HookState::Inert { source: "FO4 CK Perk Entry Point: \"Does not appear to work in Fallout 4, and is not used by any vanilla perks\"" }, subjects: None },
    Hook { index: 53, name: "Apply Reanimate Spell", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 54, name: "Set Boolean Graph Variable", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 55, name: "Mod Spell Casting Sound Event", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 56, name: "Mod Pickpocket Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 57, name: "Mod Detection Sneak Skill", state: HookState::Consumed { site: "byroredux/src/detection/tick.rs::detection_perks" }, subjects: Some(&["Target"]) },
    Hook { index: 58, name: "Mod Falling Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 59, name: "Mod Lockpick Sweet Spot", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 60, name: "Mod Sell Prices", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 61, name: "Set Pickpocket Equipped Item", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 62, name: "Set Player Gate Lockpick", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 63, name: "Set Lockpick Starting Arc", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 64, name: "Set Progression Picking", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 65, name: "Set Lockpicks Unbreakable", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 66, name: "Mod Alchemy Effectiveness", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 67, name: "Apply Weapon Swing Spell", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 68, name: "Mod Commanded Actor Limit", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 69, name: "Apply Sneaking Spell", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 70, name: "Mod Player Magic Slowdown", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 71, name: "Mod Ward Magicka Absorption Pct", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 72, name: "Mod Initial Ingredient Effects Learned", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 73, name: "Purify Alchemy Ingredients", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 74, name: "Set Filter Activation", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 75, name: "Set Dual Cast", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 76, name: "Mod Outgoing Explosion Limb Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 77, name: "Mod Enchantment Power", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 78, name: "Mod Soul Pct Captured to Weapon", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 79, name: "Mod VATS Attack Action Points", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 80, name: "Mod Reflect Damage Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 81, name: "Set Activate Label", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 82, name: "Mod Kill Experience", state: HookState::Pending { id: "PERK-HOOK-013" }, subjects: None },
    Hook { index: 83, name: "Mod Poison Dose Count", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 84, name: "Set Apply Placed Item", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 85, name: "Mod Armor Rating", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 86, name: "Mod lockpicking crime chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 87, name: "Mod ingredients harvested", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 88, name: "Mod Spell Range (Target Loc.)", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 89, name: "Mod Critical Charge Mult on Ricochet", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 90, name: "Mod lockpicking key reward chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 91, name: "Mod Auto Lockpicking Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 92, name: "Mod Auto Hacking Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 93, name: "Mod Typed Weapon Attack Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 94, name: "Mod Typed Incoming Weapon Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 95, name: "Mod Charisma Challenge Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 96, name: "Mod Sprint AP Drain Rate", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 97, name: "Mod Drawn Weapon Weight Speed Effect", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 98, name: "Set Player Gate Hacking", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 99, name: "Mod Player Explosion Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 100, name: "Mod Player Explosion Scale", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 101, name: "Set Rads To Health Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 102, name: "Mod Actor Scope Stability", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 103, name: "Mod Actor Grenade Speed Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 104, name: "Mod Explosion Force", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 105, name: "Mod VATS Penetration Min Visibility", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 106, name: "Mod Rads for Rad Health Max", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 107, name: "Mod VATS Player AP On Kill Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 108, name: "Set VATS Fill Critical Bar On Hit", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 109, name: "Mod VATS Concentrated Fire Chance Bonus", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 110, name: "Mod VATS Critical Count", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 111, name: "Mod VATS Hold Em Steady Bonus", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 112, name: "Mod Typed Spell Magnitude", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 113, name: "Mod Typed Incoming Spell Magnitude", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 114, name: "Set VATS Gun-Fu Num Targets For Crits", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 115, name: "Mod Outgoing Limb Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 116, name: "Mod Restore Action Cost Value", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 117, name: "Mod VATS Reload Action Points", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 118, name: "Mod Incoming Battery Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 119, name: "Mod VATS Critical Charge", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 120, name: "Mod Exp Location", state: HookState::Pending { id: "PERK-HOOK-013" }, subjects: None },
    Hook { index: 121, name: "Mod Exp Speech", state: HookState::Pending { id: "PERK-HOOK-013" }, subjects: None },
    Hook { index: 122, name: "Mod VATS Head Shot Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 123, name: "Mod VATS Hit Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 124, name: "Mod Incoming Explosion Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 125, name: "Mod Ammo Health Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 126, name: "Mod Hacking Guesses", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 127, name: "Mod Terminal Lockout Time", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 128, name: "Set Undetectable", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 129, name: "Invest In Vendor", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 130, name: "Mod Outgoing Limb Bash Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 131, name: "Set Run While Over Encumbered", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 132, name: "Get Component Radar Distance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 133, name: "Show Grenade Trajectory", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 134, name: "Mod Cone-of-fire Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 135, name: "Mod VATS Concentrated Fire Damage Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 136, name: "Apply Bloody Mess Spell", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 137, name: "Mod VATS Critical Fill Chance On Bank", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 138, name: "Mod VATS Critical Fill Chance On Use", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 139, name: "Set VATS Critical Fill On AP Reward", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 140, name: "Set VATS Critical Fill On Stranger", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 141, name: "Mod Gun Range Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 142, name: "Mod Scope Hold Breath AP Drain Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 143, name: "Set Force Decapitate", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 144, name: "Mod VATS Shoot Explosive Damage Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 145, name: "Mod Scrounger Fill Ammo Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 146, name: "Set Can Explode Pants", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 147, name: "Set VATS Penetration Full Damage", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 148, name: "Mod VATS Gun-Fu 2nd Target Dmg Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 149, name: "Mod VATS Gun-Fu 3rd Target Dmg Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 150, name: "Mod VATS Gun-Fu 4th+ Target Dmg Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 151, name: "Mod VATS Blitz Max Distance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 152, name: "Set VATS Blitz Max Dmg Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 153, name: "Mod VATS Blitz Dmg Bonus Dist", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 154, name: "Mod Bash Critical Chance", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 155, name: "VATS Apply Paralyzing Palm Spell", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 156, name: "Mod Fatigue for Fatigue AP Max", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
    Hook { index: 157, name: "Set Fatigue to AP Mult", state: HookState::Pending { id: UNCLASSIFIED }, subjects: None },
];
