//! Perk entry-point composition (M47.2).
//!
//! A `PERK` record's `Entry Point` entries are hooks into hardcoded game
//! calculations: the damage a weapon does, the experience a kill yields, the
//! weight an actor can carry. When the engine runs such a calculation it asks
//! this module to compose the base value with every entry the actor's perks
//! contribute to that hook:
//!
//! ```text
//! value = base
//! for each (perk, entry) of the actor, ascending (priority, perk order, entry order):
//!     if the entry's rank is the perk's current rank
//!        and every condition tab passes:
//!         value = function(value, entry data)
//! ```
//!
//! Everything below is grounded in xEdit's `wbDefinitionsFNV` /
//! `wbDefinitionsTES5` `PERK` definitions and checked against the vanilla
//! masters (`crates/plugin/examples/perk_entry_census.rs`):
//!
//! * **Rank.** `PRKE`'s rank is zero-based and an entry is authored once *per
//!   rank* it applies at ("If a specific perk entry is applicable at multiple
//!   ranks, it must be specified multiple times"). FalloutNV.esm's
//!   `DemolitionExpert` carries ×1.2 / ×1.4 / ×1.6 at ranks 0 / 1 / 2: each
//!   rank's entry is the *total* at that rank, so an actor holding rank `N`
//!   (`Perks` is one-based, 0 = not owned) gets exactly the entries with
//!   `rank == N - 1` — never the lower ranks' as well.
//! * **Functions** (the DATA byte): 1 Set, 2 Add, 3 Multiply, 4 Add Range
//!   (`value + Random(min, max)`), 5 Add AV Mult (`value + AV * x`),
//!   6 Absolute, 7 Negative Absolute, 12 Set to AV Mult (`AV * x`),
//!   13 Multiply AV Mult (`value * AV * x`), 14 Multiply 1 + AV Mult
//!   (`value * (1 + AV * x)`) — the formulas of the Creation Kit's *Perk Entry
//!   Point* page. Functions 8–11 and 15 produce a list, a choice, a spell or a
//!   text rather than a number; they are not value math and are skipped here.
//! * **Subtract table.** For three FNV hooks (53 `Modify Weapon Strength Req`,
//!   56 / 58 `Modify Damage Threshold`) function 1 is *labelled* "Subtract
//!   Value" in the GECK; vanilla `WeaponHandling` (hook 53, function 1, 2.0:
//!   "−2 Strength requirement") and `PiercingStrike` (hook 58, function 1,
//!   15.0) confirm it subtracts.
//! * **Condition tabs.** Each entry's conditions are split by `PRKC` tab. Tab 0
//!   is the perk owner; the other tabs are subjects the *calculation* supplies
//!   (the weapon, the target, the attacker, …). A tab whose subject the caller
//!   did not supply and that carries conditions makes the entry inapplicable —
//!   guessing "yes" would hand every perk bonus to every weapon. A weapon is not
//!   an entity, so the weapon tab's subject is [`WeaponSubject`], a scratch entity
//!   lent the attacker's weapon base form for one composition
//!   (`docs/prd/perk-entry-points.md`, PERK-SUB-002, §10 Q4).
//! * **Priority.** FO3/FNV and Skyrim compose in ascending priority, ties in the
//!   order the actor's perks and the record's entries were authored. The Skyrim
//!   CK says a higher number "takes precedence" while the Fallout 4 CK says the
//!   lower number does, and no vanilla FO3/FNV entry has a non-zero priority, so
//!   the choice is only observable on Skyrim (where a `Set Value` carries the
//!   high number, e.g. `EagleEye30`'s priority 15 against ×-multipliers at 0 —
//!   a `Set` that "takes precedence" is one applied last). The direction is a
//!   property of the dialect ([`PerkEntryPointDialect::composes_descending_priority`],
//!   PERK-DIA-004): Fallout 4 composes descending, so its lowest number applies
//!   last. It is one function, [`compose_order_key`].
//!
//! The table is built once per load order from `EsmIndex::perks`
//! ([`install_perk_entry_points`]) and is not saved — it is re-derived from the
//! masters every boot, like the Story Manager tree. FO3/FNV, Skyrim and Fallout 4
//! only: the other games' `PERK` entry layout is not established, so their table is
//! empty and every composition returns its base value.

use std::collections::HashMap;
use std::sync::Arc;

use byroredux_core::character::Perks;
use byroredux_core::ecs::components::ActorValues;
use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::world::World;
use byroredux_core::character::PerkEntryPointDialect;
use byroredux_plugin::esm::records::{
    ActorValueRef, EsmIndex, ItemKind, PerkConditionTab, PerkEntryBody, PerkFunctionData,
};

use crate::condition::{evaluate, ConditionContext};
use crate::story_manager::StoryManagerRng;

/// FO3 / FNV entry-point indices (`wbPERKEntryPoints`, xEdit
/// `wbDefinitionsFNV`; FO3 shares 0..=36). Only the hooks the engine
/// consumes are named.
pub mod fnv {
    pub const CALCULATE_WEAPON_DAMAGE: u8 = 0;
    /// `Calculate My Critical Hit Chance` (FO3 / FNV): modifies a weapon hit's critical chance; `SetLasersForFunPerk`
    /// adds 2.0 / 4.0 for Energy Weapons, `LaserCommander` adds 10.0 for its laser list, and `Ninja` multiplies by
    /// 1.15 for melee / unarmed. The weapon is tab 1 and the target tab 2.
    pub const CALCULATE_MY_CRITICAL_HIT_CHANCE: u8 = 1;
    pub const CALCULATE_MY_CRITICAL_HIT_DAMAGE: u8 = 2;
    /// `Modify Enemy Critical Hit Chance` (FO3 / FNV): modifies an enemy's critical chance against the perk owner;
    /// `MS03DreamCrusherPerk` ("Dream Crusher") multiplies it by 0.5. The attacker's weapon is tab 1 and the
    /// attacker tab 2.
    pub const MODIFY_ENEMY_CRITICAL_HIT_CHANCE: u8 = 36;
    /// `Knockdown Chance` (FNV): modifies an attack's knockdown probability (a 0..1 chance); `SuperSlam` sets it to
    /// 0.15 or 0.30 under its weapon-type conditions. The weapon is tab 1.
    pub const KNOCKDOWN_CHANCE: u8 = 52;
    pub const ADJUST_EXPERIENCE_POINTS: u8 = 9;
    /// `Calculate Mine Explode Chance`: "Run when the player comes within proximity of an armed mine; Modifies the
    /// default chance of 100%" (GECK *Entry Point*).
    pub const CALCULATE_MINE_EXPLODE_CHANCE: u8 = 4;
    /// `Modify Positive Chem Duration`: "Run when the player takes a chem" (GECK *Entry Point*).
    pub const MODIFY_POSITIVE_CHEM_DURATION: u8 = 25;
    pub const MODIFY_RUN_SPEED: u8 = 42;
    pub const MODIFY_ATTACK_SPEED: u8 = 43;
    pub const MODIFY_RADIATION_CONSUMED: u8 = 44;
    pub const MODIFY_LIGHT_ITEMS: u8 = 55;
    pub const ADJUST_GAINED_SKILL_POINTS: u8 = 10;
    pub const GET_MAX_CARRY_WEIGHT: u8 = 22;
    /// `Add Leveled List On Death`: the owner's kill adds the entry's leveled list to the victim.
    pub const ADD_LEVELED_LIST_ON_DEATH: u8 = 21;
    /// `Player Kill AP Reward`: the AP a VATS sequence that kills restores.
    pub const PLAYER_KILL_AP_REWARD: u8 = 35;
    /// `Has Concentrated Fire` (xEdit `wbDefinitionsFNV` / `FO3` entry 33): the vanilla
    /// `ConcentratedFire` perk authors one Set-to-1.0 entry here.
    pub const HAS_CONCENTRATED_FIRE: u8 = 33;
    pub const MODIFY_DAMAGE_THRESHOLD_DEFENDER: u8 = 56;
    pub const MODIFY_DAMAGE_THRESHOLD_ATTACKER: u8 = 58;
    /// `Calculate To Hit Chance`: the GECK runs it "when the player queues a shot in VATS" (§10 Q6).
    pub const CALCULATE_TO_HIT_CHANCE: u8 = 8;
    pub const ACTION_POINT_REGEN: u8 = 39;
    pub const ACTION_POINT_COST: u8 = 40;
    /// `Activate`: "Run when the player activates something" (GECK *Entry Point*).
    pub const ACTIVATE: u8 = 27;
    /// `Ignore Running During Detection`: "If the value is modified to be non-zero, running will be ignored"
    /// (GECK *Entry Point*); vanilla Silent Running authors one entry here (M65, SNK-PERK-003).
    pub const IGNORE_RUNNING_DURING_DETECTION: u8 = 31;
    /// `Ignore Locked Terminal`: "Run when the player attempts to activate a locked terminal; if the value is
    /// modified to be non-zero, another chance will be granted" (GECK *Entry Point*). Vanilla `ComputerWhiz`
    /// authors one Set-to-1.0 entry here.
    pub const IGNORE_LOCKED_TERMINAL: u8 = 20;
    /// `Ignore Broken Lock`: "Run when the player attempts to open a broken lock; if the value is modified to be
    /// non-zero, another chance will be granted" (GECK *Entry Point*). Vanilla `Infiltrator` authors one
    /// Set-to-1.0 entry here.
    pub const IGNORE_BROKEN_LOCK: u8 = 32;
    /// `Modify Addiction Chance`: "Run when the player takes a drug; Modifies the chance that the player will
    /// become addicted" (GECK *Entry Point*). Vanilla `ChemResistant` authors one Multiply-0.5 entry here.
    pub const MODIFY_ADDICTION_CHANCE: u8 = 23;
    /// `Adjust Book Skill Points`: "Run when the player reads a book; Modifies the skill points gained"
    /// (GECK *Entry Point*). Vanilla `Comprehension` adds one point here (function 2, 1.0).
    pub const ADJUST_BOOK_SKILL_POINTS: u8 = 11;
    /// `Has Paralyzing Palm` (xEdit `wbPERKEntryPoints` 29; GECK *Entry Point*: "Run when the player enters
    /// VATS … If the value is modified to be non-zero, the player may use the paralyzing palm"). Vanilla
    /// `ParalyzingPalm` authors one Set-to-1.0 entry here.
    pub const HAS_PARALYZING_PALM: u8 = 29;
    /// `Has Unarmed Forward Power Attack` (xEdit 61; FNV only): `LegionAssault` authors one Set-to-1.0 entry.
    pub const HAS_UNARMED_FORWARD_POWER_ATTACK: u8 = 61;
    /// `Has Unarmed Back Power Attack` (xEdit 62; FNV only): `RangerTakedown` authors one Set-to-1.0 entry.
    pub const HAS_UNARMED_BACK_POWER_ATTACK: u8 = 62;
    /// `Has Unarmed Counter Attack` (xEdit 64; FNV only): `ScribeCounter` authors one Set-to-1.0 entry.
    pub const HAS_UNARMED_COUNTER_ATTACK: u8 = 64;
    /// `Has Unarmed Left Power Attack` (xEdit 65; FNV only): `KhanTrick` authors one Set-to-1.0 entry.
    pub const HAS_UNARMED_LEFT_POWER_ATTACK: u8 = 65;
    /// `Has Unarmed Right Power Attack` (xEdit 66; FNV only): `KhanTrick` authors one Set-to-1.0 entry.
    pub const HAS_UNARMED_RIGHT_POWER_ATTACK: u8 = 66;
    /// GECK *See Enemy Health*. FalloutNV.esm LivingAnatomy sets this flag to one.
    pub const SEE_ENEMY_HEALTH: u8 = 47;
    /// `Has Jury Rigging` (FNV only): the GECK *Entry Point* describes the alternate, broader repair lists;
    /// `JuryRigging` authors one Set-to-1.0 entry.
    pub const HAS_JURY_RIGGING: u8 = 48;
    /// `Modify Item Damage` (FNV only): "Modifies the damage dealt to an equipped item's health"
    /// (GECK *Entry Point*); `BuiltToDestroy` ×1.15, `FullMaintenance` ×0.25, `RegularMaintenance` ×0.5.
    pub const MODIFY_ITEM_DAMAGE: u8 = 68;
    /// `Modify Chance for Ammo Item` (FNV only): "Modifies the chance of receiving casings or drained
    /// ammunition. Each ammo type has its own chance" (GECK *Entry Point*); `HandLoader` (Guns) and
    /// `VigilantRecycler` (Energy Weapons) author Multiply-2.0 entries.
    pub const MODIFY_CHANCE_FOR_AMMO_ITEM: u8 = 57;
    /// `Mysterious Stranger` (FO3 / FNV): "Run when the player enters VATS … If the value is modified to be
    /// non-zero, the mysterious stranger may appear" (GECK *Entry Point*); the vanilla perk Sets 1.0.
    pub const MYSTERIOUS_STRANGER: u8 = 28;
    /// `Miss Fortune` (FNV only): the GECK *Entry Point* names the VATS helper that may appear when non-zero;
    /// `MissFortunePerk` Sets 1.0.
    pub const MISS_FORTUNE: u8 = 41;
    /// `Has Meltdown` (FNV only): enemies killed with Energy Weapons explode (GECK *Entry Point*); `Meltdown`
    /// Sets 1.0.
    pub const HAS_MELTDOWN: u8 = 46;
    /// `VATS HelperChance` (FNV only): modifies the chance of a VATS helper appearing; `VATSHelperChallengePerk`
    /// ("Friendly Help") authors Multiply 2.0.
    pub const VATS_HELPER_CHANCE: u8 = 67;
    /// `Calculate Gun Spread` (FNV only): runs when the player's gun spread is calculated; `FastShot` and
    /// `TriggerDiscipline` multiply it (×1.2 / ×0.8), `NVWeaponSpreadPenalty1` adds 1.0, and
    /// `NVSteadyChemPerk` sets it to 0.0. The weapon is tab 1.
    pub const CALCULATE_GUN_SPREAD: u8 = 34;
    /// `Reload Speed` (FNV only): modifies the reload speed with the weapon on tab 1; `RapidReload` multiplies
    /// it by 1.25.
    pub const RELOAD_SPEED: u8 = 37;
    /// `Equip Speed` (FNV only): modifies the equip speed with the weapon on tab 1; `QuickDraw` multiplies it by
    /// 1.5.
    pub const EQUIP_SPEED: u8 = 38;
    /// `Modify Weapon Strength Req` (FNV only): modifies the weapon's Strength requirement (function 1 subtracts
    /// on this hook); `WeaponHandling` subtracts 2.0.
    pub const MODIFY_WEAPON_STRENGTH_REQ: u8 = 53;
    /// `Modify Aiming Move Speed` (FNV only): modifies the targeting movement/speed term with the weapon on tab
    /// 1; `RunNGun` multiplies it by 2.0.
    pub const MODIFY_AIMING_MOVE_SPEED: u8 = 54;
    /// `Modify Throwing Velocity` (FNV only): modifies the velocity of a thrown weapon with the weapon on tab 1;
    /// `HeaveHo` multiplies it by 1.5 and `LooseCannon` by 0.75 for the weapons of `PerkLooseCannonWeapons`.
    pub const MODIFY_THROWING_VELOCITY: u8 = 59;
    /// `Adjust Explosion Radius` (FNV only): modifies the radius of the player's explosions with the weapon on
    /// tab 1; `SplashDamage` multiplies it by 1.25.
    pub const ADJUST_EXPLOSION_RADIUS: u8 = 72;
}

/// Skyrim entry-point indices (`wbEntryPointsEnum`, xEdit `wbDefinitionsTES5`).
pub mod skyrim {
    pub const CALCULATE_WEAPON_DAMAGE: u8 = 0;
    pub const CALCULATE_MY_CRITICAL_HIT_CHANCE: u8 = 1;
    pub const CALCULATE_MY_CRITICAL_HIT_DAMAGE: u8 = 2;
    pub const GET_MAX_CARRY_WEIGHT: u8 = 10;
    /// `Add Leveled List On Death` (`wbEntryPointsEnum` index 9).
    pub const ADD_LEVELED_LIST_ON_DEATH: u8 = 9;
    /// `Activate`: a choice "in addition to the normal activation prompt" (CK *Perk Entry Point*).
    pub const ACTIVATE: u8 = 14;
    /// `Ignore Running During Detection` (M65, SNK-PERK-003).
    pub const IGNORE_RUNNING_DURING_DETECTION: u8 = 15;
    /// `Mod Sneak Attack Mult` (M65, SNK-PERK-005): over the weapon class's base multiplier
    /// (`SkyrimSE.exe` `0x1407f1b69`), tabs weapon and target.
    pub const MOD_SNEAK_ATTACK_MULT: u8 = 18;
    pub const MOD_ATTACK_DAMAGE: u8 = 35;
    /// `Mod Detection Light` (M65, SNK-PERK-004): the light level the owner is seen in, "the Sneak and
    /// Invisibility actor values are applied after this entry point runs" (CK *Perk Entry Point*).
    pub const MOD_DETECTION_LIGHT: u8 = 47;
    /// `Mod Detection Movement`: the visual movement multiplier (`0x14041d0af`, V18).
    pub const MOD_DETECTION_MOVEMENT: u8 = 48;
    /// `Mod Detection Sneak Skill`: the owner's sneak skill as a detection target (`0x14041ce35`, V18).
    pub const MOD_DETECTION_SNEAK_SKILL: u8 = 57;
    pub const MOD_INCOMING_DAMAGE: u8 = 36;
    /// `Mod Tempering Health` (xEdit `wbEntryPointsEnum`, TES5 index 76): what the Smithing material perks
    /// (Steel Smithing and kin) multiply when improving an item.
    pub const MOD_TEMPERING_HEALTH: u8 = 76;
}

/// Fallout 4 entry-point indices (`wbEntryPointsEnum`, xEdit `wbDefinitionsFO4`, 0-157). Only the hooks the
/// engine consumes are named.
pub mod fo4 {
    /// `Add Leveled List On Death`.
    pub const ADD_LEVELED_LIST_ON_DEATH: u8 = 9;
    /// `Set Max Carry Weight`.
    pub const SET_MAX_CARRY_WEIGHT: u8 = 10;
    /// `Activate`.
    pub const ACTIVATE: u8 = 14;
    /// `Mod Weapon Attack Damage`: the outgoing weapon-damage calculation. Of the two FO4 hooks that could be
    /// it, vanilla `Fallout4.esm` authors 154 entries on this one, every weapon-class perk among them
    /// (Rifleman, Gunslinger, Heavy Gunner, ...) with a weapon-keyword `HasKeyword` on tab 1; hook 93 holds four,
    /// all damage-type scoped (`EPIsDamageType` on tab 2: Nuclear Physicist and kin) (PERK-HOOK-010).
    pub const MOD_WEAPON_ATTACK_DAMAGE: u8 = 35;
    /// `Mod Typed Weapon Attack Damage`: damage scoped to a damage type, not the outgoing calculation.
    pub const MOD_TYPED_WEAPON_ATTACK_DAMAGE: u8 = 93;
    /// `Ignore Running During Detection`: `Fallout4.exe` composes it from 0 on the detection target, and a
    /// non-zero result drops running and, while sneaking, movement (`0x140cc08cf`, #6996).
    pub const IGNORE_RUNNING_DURING_DETECTION: u8 = 15;
    /// `Mod Sneak Attack Mult`, over the weapon class's multiplier (`0x140e3a1d9`).
    pub const MOD_SNEAK_ATTACK_MULT: u8 = 18;
    /// `Mod Detection Light`, over the light level after night eye (`0x140cc095f`).
    pub const MOD_DETECTION_LIGHT: u8 = 47;
    /// `Mod Detection Movement`, over the light-movement term before its 1 is added (`0x1406c8a7c`).
    pub const MOD_DETECTION_MOVEMENT: u8 = 48;
    /// `Mod Detection Sneak Skill`, over the target's Sneak in the agility term (`0x140cc08b6`).
    pub const MOD_DETECTION_SNEAK_SKILL: u8 = 57;
    /// `Mod Exp`: "Modifies all EXP earned by the perk owner" (FO4 CK entry-point template). Vanilla authors 40
    /// entries on it in `Fallout4.esm`, every one *Multiply Value* (function 3): the temporary XP bonuses
    /// (Well Rested, Lover's Embrace, Quiet Reflection, the Squirrel Stew food perk, the companion bonus) and
    /// Idiot Savant's three ranks, whose chance entries test Intelligence and *GetRandomPercent* on tab 0.
    pub const MOD_EXP: u8 = 22;
}

/// An engine calculation a perk can modify (PERK-DIA-002). A consumer names the calculation; the dialect maps it
/// to a hook index here and nowhere else, so the per-game difference is a row of this table, never a branch in
/// combat, encumbrance or tempering. A calculation the dialect has no hook for composes to its base value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerkCalculation {
    /// The experience the owner earns: FO3 / FNV *Adjust Experience Points* ("Run when the player gains any
    /// experience", GECK *Entry Point*) and Fallout 4 *Mod Exp* ("Modifies all EXP earned by the perk owner", FO4
    /// CK entry-point template). Composed over a kill's reward and over a script's non-direct grant.
    ExperienceGain,
    /// The skill points a level-up banks (FO3 / FNV *Adjust Gained Skill Points*).
    GainedSkillPoints,
    /// The weight an actor can carry.
    MaxCarryWeight,
    /// Whether VATS offers Concentrated Fire (FO3 / FNV *Has Concentrated Fire*), a flag composed from 0.
    ConcentratedFire,
    /// The improvement a smithing material perk gives a tempered item (Skyrim *Mod Tempering Health*).
    TemperingHealth,
    /// *Add Leveled List On Death* (FO3 / FNV 21, Skyrim 9): the leveled lists a kill adds to the victim.
    DeathLeveledList,
    /// The action points a VATS sequence that kills restores (FO3 / FNV *Player Kill AP Reward*), from a base of 0.
    PlayerKillApReward,
    /// The damage the perk owner's strike deals, before the target's resistances: FO3 / FNV *Calculate Weapon
    /// Damage* (0), Skyrim *Mod Attack Damage* (35, "applied to the base weapon damage"), FO4 *Mod Weapon Attack
    /// Damage* (35).
    WeaponDamage,
    /// Skyrim's *Calculate Weapon Damage* (0), the "projected damage to a target", composed after
    /// [`Self::WeaponDamage`]. FO3 / FNV's hook 0 is [`Self::WeaponDamage`] itself and Fallout 4's index 0 is
    /// *Mod Breath Timer*, so neither has one.
    ProjectedWeaponDamage,
    /// The chance of a VATS shot the player queues (FO3 / FNV *Calculate To Hit Chance*, §10 Q6).
    VatsHitChance,
    VatsActionPointCost,
    ActionPointRegen,
    /// The player's activation of a reference (FO3 / FNV 27, Skyrim and Fallout 4 14): its *Add Activate
    /// Choice* entries (PERK-HOOK-007). *Run Immediately* runs beside the default activation, or in its place
    /// with *Replace Default* (CK *Perk Entry Point*); a passing choice holds the activation on the
    /// engine-native message-box page until the player answers (PERK-HOOK-012).
    Activate,
    /// *Ignore Running During Detection* (FO3 / FNV 31, Skyrim 15; M65 SNK-PERK-003): a flag composed from 0, a
    /// non-zero result removes the running term from the owner's detection value.
    IgnoreRunningDuringDetection,
    /// Whether a locked-out terminal grants the player another hack attempt (FO3 / FNV 20, *Ignore Locked
    /// Terminal*): a flag composed from 0.
    IgnoreLockedTerminal,
    /// Whether a broken lock grants the player another pick attempt (FO3 / FNV 32, *Ignore Broken Lock*): a flag
    /// composed from 0.
    IgnoreBrokenLock,
    /// A sneak attack's multiplier (Skyrim *Mod Sneak Attack Mult*, 18; M65 SNK-PERK-005).
    SneakAttackMult,
    /// The light level the owner is detected in (Skyrim 47; M65 SNK-PERK-004).
    DetectionLight,
    /// The owner's visual movement multiplier as a detection target (Skyrim 48).
    DetectionMovement,
    /// The owner's sneak skill as a detection target (Skyrim 57).
    DetectionSneakSkill,
    /// The critical damage of the owner's critical hit (FO3 / FNV 2). The engine's only critical is the sneak
    /// attack's: it rolls none otherwise.
    CriticalDamage,
    /// The chance, out of 100, that a placed mine trips when the owner comes near (FO3 / FNV 4).
    MineTriggerChance,
    /// The seconds a chem's beneficial effects last on the owner (FO3 / FNV 25).
    ChemDuration,
    /// The fraction that taking a drug addicts the owner (FO3 / FNV 23), through the GECK *Addiction
    /// Formula*'s *Modify Addiction Chance* hook.
    AddictionChance,
    /// The multiplier on the owner's running speed (FNV 42).
    RunSpeed,
    /// The multiplier on the owner's attack rate (FNV 43).
    AttackSpeed,
    /// The radiation the owner takes in from something consumed (FNV 44).
    RadiationConsumed,
    /// A flag composed from 0: non-zero makes the owner's light items weigh half (FNV 55).
    LightItems,
    /// Whether an FO3 / FNV actor's unarmed VATS attacks may trigger Paralyzing Palm (hook 29), a flag
    /// composed from 0.
    ParalyzingPalm,
    /// Whether the owner knows the forward unarmed power attack (FNV 61, `LegionAssault`), a flag from 0.
    UnarmedForwardPowerAttack,
    /// Whether the owner knows the backward unarmed power attack (FNV 62, `RangerTakedown`), a flag from 0;
    /// its tabs are the attacker's weapon and the target.
    UnarmedBackPowerAttack,
    /// Whether the owner knows the unarmed counter attack after a block (FNV 64, `ScribeCounter`), a flag from
    /// 0; its tabs are the attacker's weapon and the target.
    UnarmedCounterAttack,
    /// Whether the owner knows the left unarmed power attack (FNV 65, `KhanTrick`), a flag from 0.
    UnarmedLeftPowerAttack,
    /// Whether the owner knows the right unarmed power attack (FNV 66, `KhanTrick`), a flag from 0.
    UnarmedRightPowerAttack,
    /// The skill points one read of a skill book grants (FNV 11, *Adjust Book Skill Points*): the book's
    /// one-point base through `Comprehension`'s +1 entry.
    BookSkillPoints,
    /// Whether to show health for the living actor under the crosshair.
    SeeEnemyHealth,
    /// Whether field repair is available (FNV 48, *Has Jury Rigging*): a flag composed from 0.
    JuryRigging,
    /// The condition damage an actor's equipped item takes (FNV 68, *Modify Item Damage*).
    ItemDamage,
    /// The chance, out of 100, that firing recovers an ammo item (FNV 57, *Modify Chance for Ammo Item*).
    AmmoCaseChance,
    /// Whether the Mysterious Stranger may appear at the end of a VATS sequence (FO3 / FNV 28).
    MysteriousStranger,
    /// Whether Miss Fortune may appear at the end of a VATS sequence (FNV 41).
    MissFortune,
    /// Whether a player's Energy Weapon kill triggers a Meltdown explosion (FNV 46).
    HasMeltdown,
    /// The chance that a VATS helper appears at the end of a sequence (FNV 67, *VATS HelperChance*).
    VatsHelperChance,
    /// The player's gun spread before projectiles leave the barrel (FNV 34, *Calculate Gun Spread*).
    GunSpread,
    /// The speed multiplier on reloading a weapon (FNV 37, *Reload Speed*).
    ReloadSpeed,
    /// The speed multiplier on equipping a weapon (FNV 38, *Equip Speed*).
    EquipSpeed,
    /// The weapon's Strength requirement (FNV 53, *Modify Weapon Strength Req*; function 1 subtracts).
    WeaponStrengthReq,
    /// The multiplier on the aiming-movement term (FNV 54, *Modify Aiming Move Speed*).
    AimingMoveSpeed,
    /// The velocity of a thrown weapon (FNV 59, *Modify Throwing Velocity*).
    ThrowingVelocity,
    /// The radius of a player explosion (FNV 72, *Adjust Explosion Radius*).
    ExplosionRadius,
    /// An attacker's critical hit chance (FO3 / FNV 1, *Calculate My Critical Hit Chance*).
    CriticalChance,
    /// An enemy's critical hit chance against the perk owner (FO3 / FNV 36, *Modify Enemy Critical Hit Chance*).
    EnemyCriticalHitChance,
    /// The chance an attack knocks its target down (FNV 52, *Knockdown Chance*).
    KnockdownChance,
}

impl PerkCalculation {
    /// The hook index of this calculation in `dialect`, if it has one.
    pub fn hook(self, dialect: PerkEntryPointDialect) -> Option<u8> {
        use PerkEntryPointDialect::{Fallout3NV, Fallout4, Skyrim};
        match (self, dialect) {
            (Self::ExperienceGain, Fallout3NV) => Some(fnv::ADJUST_EXPERIENCE_POINTS),
            (Self::ExperienceGain, Fallout4) => Some(fo4::MOD_EXP),
            (Self::GainedSkillPoints, Fallout3NV) => Some(fnv::ADJUST_GAINED_SKILL_POINTS),
            (Self::MaxCarryWeight, Fallout3NV) => Some(fnv::GET_MAX_CARRY_WEIGHT),
            (Self::MaxCarryWeight, Skyrim) => Some(skyrim::GET_MAX_CARRY_WEIGHT),
            (Self::MaxCarryWeight, Fallout4) => Some(fo4::SET_MAX_CARRY_WEIGHT),
            (Self::ConcentratedFire, Fallout3NV) => Some(fnv::HAS_CONCENTRATED_FIRE),
            (Self::TemperingHealth, Skyrim) => Some(skyrim::MOD_TEMPERING_HEALTH),
            (Self::PlayerKillApReward, Fallout3NV) => Some(fnv::PLAYER_KILL_AP_REWARD),
            (Self::DeathLeveledList, Fallout3NV) => Some(fnv::ADD_LEVELED_LIST_ON_DEATH),
            (Self::DeathLeveledList, Skyrim) => Some(skyrim::ADD_LEVELED_LIST_ON_DEATH),
            (Self::DeathLeveledList, Fallout4) => Some(fo4::ADD_LEVELED_LIST_ON_DEATH),
            (Self::WeaponDamage, Fallout3NV) => Some(fnv::CALCULATE_WEAPON_DAMAGE),
            (Self::WeaponDamage, Skyrim) => Some(skyrim::MOD_ATTACK_DAMAGE),
            (Self::WeaponDamage, Fallout4) => Some(fo4::MOD_WEAPON_ATTACK_DAMAGE),
            (Self::ProjectedWeaponDamage, Skyrim) => Some(skyrim::CALCULATE_WEAPON_DAMAGE),
            (Self::VatsHitChance, Fallout3NV) => Some(fnv::CALCULATE_TO_HIT_CHANCE),
            (Self::VatsActionPointCost, Fallout3NV) => Some(fnv::ACTION_POINT_COST),
            (Self::ActionPointRegen, Fallout3NV) => Some(fnv::ACTION_POINT_REGEN),
            (Self::Activate, Fallout3NV) => Some(fnv::ACTIVATE),
            (Self::Activate, Skyrim) => Some(skyrim::ACTIVATE),
            (Self::Activate, Fallout4) => Some(fo4::ACTIVATE),
            (Self::IgnoreRunningDuringDetection, Fallout3NV) => Some(fnv::IGNORE_RUNNING_DURING_DETECTION),
            (Self::IgnoreRunningDuringDetection, Skyrim) => Some(skyrim::IGNORE_RUNNING_DURING_DETECTION),
            (Self::IgnoreRunningDuringDetection, Fallout4) => Some(fo4::IGNORE_RUNNING_DURING_DETECTION),
            (Self::IgnoreLockedTerminal, Fallout3NV) => Some(fnv::IGNORE_LOCKED_TERMINAL),
            (Self::IgnoreBrokenLock, Fallout3NV) => Some(fnv::IGNORE_BROKEN_LOCK),
            (Self::SneakAttackMult, Skyrim) => Some(skyrim::MOD_SNEAK_ATTACK_MULT),
            (Self::SneakAttackMult, Fallout4) => Some(fo4::MOD_SNEAK_ATTACK_MULT),
            (Self::DetectionLight, Skyrim) => Some(skyrim::MOD_DETECTION_LIGHT),
            (Self::DetectionLight, Fallout4) => Some(fo4::MOD_DETECTION_LIGHT),
            (Self::DetectionMovement, Skyrim) => Some(skyrim::MOD_DETECTION_MOVEMENT),
            (Self::DetectionMovement, Fallout4) => Some(fo4::MOD_DETECTION_MOVEMENT),
            (Self::DetectionSneakSkill, Skyrim) => Some(skyrim::MOD_DETECTION_SNEAK_SKILL),
            (Self::DetectionSneakSkill, Fallout4) => Some(fo4::MOD_DETECTION_SNEAK_SKILL),
            (Self::CriticalDamage, Fallout3NV) => Some(fnv::CALCULATE_MY_CRITICAL_HIT_DAMAGE),
            (Self::MineTriggerChance, Fallout3NV) => Some(fnv::CALCULATE_MINE_EXPLODE_CHANCE),
            (Self::ChemDuration, Fallout3NV) => Some(fnv::MODIFY_POSITIVE_CHEM_DURATION),
            (Self::AddictionChance, Fallout3NV) => Some(fnv::MODIFY_ADDICTION_CHANCE),
            (Self::RunSpeed, Fallout3NV) => Some(fnv::MODIFY_RUN_SPEED),
            (Self::AttackSpeed, Fallout3NV) => Some(fnv::MODIFY_ATTACK_SPEED),
            (Self::RadiationConsumed, Fallout3NV) => Some(fnv::MODIFY_RADIATION_CONSUMED),
            (Self::LightItems, Fallout3NV) => Some(fnv::MODIFY_LIGHT_ITEMS),
            (Self::ParalyzingPalm, Fallout3NV) => Some(fnv::HAS_PARALYZING_PALM),
            (Self::UnarmedForwardPowerAttack, Fallout3NV) => Some(fnv::HAS_UNARMED_FORWARD_POWER_ATTACK),
            (Self::UnarmedBackPowerAttack, Fallout3NV) => Some(fnv::HAS_UNARMED_BACK_POWER_ATTACK),
            (Self::UnarmedCounterAttack, Fallout3NV) => Some(fnv::HAS_UNARMED_COUNTER_ATTACK),
            (Self::UnarmedLeftPowerAttack, Fallout3NV) => Some(fnv::HAS_UNARMED_LEFT_POWER_ATTACK),
            (Self::UnarmedRightPowerAttack, Fallout3NV) => Some(fnv::HAS_UNARMED_RIGHT_POWER_ATTACK),
            (Self::BookSkillPoints, Fallout3NV) => Some(fnv::ADJUST_BOOK_SKILL_POINTS),
            (Self::SeeEnemyHealth, Fallout3NV) => Some(fnv::SEE_ENEMY_HEALTH),
            (Self::JuryRigging, Fallout3NV) => Some(fnv::HAS_JURY_RIGGING),
            (Self::ItemDamage, Fallout3NV) => Some(fnv::MODIFY_ITEM_DAMAGE),
            (Self::AmmoCaseChance, Fallout3NV) => Some(fnv::MODIFY_CHANCE_FOR_AMMO_ITEM),
            (Self::MysteriousStranger, Fallout3NV) => Some(fnv::MYSTERIOUS_STRANGER),
            (Self::MissFortune, Fallout3NV) => Some(fnv::MISS_FORTUNE),
            (Self::HasMeltdown, Fallout3NV) => Some(fnv::HAS_MELTDOWN),
            (Self::VatsHelperChance, Fallout3NV) => Some(fnv::VATS_HELPER_CHANCE),
            (Self::GunSpread, Fallout3NV) => Some(fnv::CALCULATE_GUN_SPREAD),
            (Self::ReloadSpeed, Fallout3NV) => Some(fnv::RELOAD_SPEED),
            (Self::EquipSpeed, Fallout3NV) => Some(fnv::EQUIP_SPEED),
            (Self::WeaponStrengthReq, Fallout3NV) => Some(fnv::MODIFY_WEAPON_STRENGTH_REQ),
            (Self::AimingMoveSpeed, Fallout3NV) => Some(fnv::MODIFY_AIMING_MOVE_SPEED),
            (Self::ThrowingVelocity, Fallout3NV) => Some(fnv::MODIFY_THROWING_VELOCITY),
            (Self::ExplosionRadius, Fallout3NV) => Some(fnv::ADJUST_EXPLOSION_RADIUS),
            (Self::CriticalChance, Fallout3NV) => Some(fnv::CALCULATE_MY_CRITICAL_HIT_CHANCE),
            (Self::EnemyCriticalHitChance, Fallout3NV) => Some(fnv::MODIFY_ENEMY_CRITICAL_HIT_CHANCE),
            (Self::KnockdownChance, Fallout3NV) => Some(fnv::KNOCKDOWN_CHANCE),
            _ => None,
        }
    }
}

/// The entry-point dialect of the loaded perk table; `None` when the world has no table.
fn loaded_dialect(world: &World) -> PerkEntryPointDialect {
    world.try_resource::<PerkEntryTable>().map_or(PerkEntryPointDialect::None, |table| table.dialect())
}

/// Compose `base` through the hook of `calculation` in the loaded dialect (PERK-DIA-002); `base` when the world
/// has no perk table or the dialect has no hook for it. `tab_subjects` are as for [`compose_entry_point`].
pub fn compose_calculation(
    world: &World,
    owner: EntityId,
    calculation: PerkCalculation,
    base: f32,
    tab_subjects: &[Option<EntityId>],
) -> f32 {
    match calculation.hook(loaded_dialect(world)) {
        Some(hook) => compose_entry_point(world, owner, hook, base, tab_subjects),
        None => base,
    }
}

/// The value math of one entry, resolved from its function byte and EPFD.
#[derive(Debug, Clone, PartialEq)]
pub enum PerkOp {
    /// `value = x` — or `value - x` on the FNV subtract-table hooks.
    Set(f32),
    Subtract(f32),
    Add(f32),
    Multiply(f32),
    /// `value + Random(min, max)`.
    AddRange { min: f32, max: f32 },
    /// `value + AV * mult` (function 5).
    AddAvMult { avif: Option<u32>, mult: f32 },
    /// `AV * mult` (function 12).
    SetToAvMult { avif: Option<u32>, mult: f32 },
    /// `value * AV * mult` (function 13).
    MultiplyAvMult { avif: Option<u32>, mult: f32 },
    /// `value * (1 + AV * mult)` (function 14).
    MultiplyOnePlusAvMult { avif: Option<u32>, mult: f32 },
    Absolute,
    NegativeAbsolute,
}

/// One entry-point entry, resolved for composition.
#[derive(Debug, Clone, PartialEq)]
pub struct PerkEntryPointEntry {
    /// Zero-based rank the entry applies at (see the module docs).
    pub rank: u8,
    pub priority: u8,
    pub entry_point: u8,
    pub op: PerkOp,
    /// Fallout 4 `EPFB` "Perk Entry ID": the id the entry's `Fragment_Entry_NN` script fragment is keyed by
    /// (PERK-HOOK-008). `None` on every other dialect.
    pub entry_id: Option<u16>,
    /// Conditions per `PRKC` tab.
    pub tabs: Vec<PerkConditionTab>,
}

/// What a `Quest` or `Ability` entry carries (PERK-BODY): neither is a value on a hook, so neither is in
/// the composition table.
#[derive(Debug, Clone, PartialEq)]
pub enum PerkBodyKind {
    /// "Spells and Abilities added in this way will be removed when the Perk is removed" (CK *Perk*).
    Ability { spell: u32 },
    /// An `Add Leveled List` function entry (function 8) on a hook: the list the perk owner's kill adds to the
    /// victim (PERK-HOOK-006). Not value math, so not in the composition table.
    LeveledList { entry_point: u8, list: u32 },
    /// An `Add Activate Choice` function entry (function 9) on a hook: a choice the player's activation offers
    /// or runs, and what it runs (PERK-HOOK-007, PERK-HOOK-012). Not value math, so not in the composition table.
    ActivateChoice { entry_point: u8, choice: Arc<PerkActivateChoice> },
    /// "A Quest Perk Entry will start a specified quest and set it to a specified stage" (CK *Perk*).
    Quest { quest: u32, stage: u16 },
}

/// One `Quest` / `Ability` entry, resolved for the acquisition path.
#[derive(Debug, Clone, PartialEq)]
pub struct PerkBodyEntry {
    /// Zero-based rank the entry is authored for, as [`PerkEntryPointEntry::rank`].
    pub rank: u8,
    pub kind: PerkBodyKind,
    /// Conditions per `PRKC` tab. No vanilla master authors any on a Quest or Ability entry.
    pub tabs: Vec<PerkConditionTab>,
}

/// Whether an entry authored for zero-based `entry_rank` applies to an actor holding a perk at the one-based
/// `held_rank` (`0` = not held). One rule for every body and every hook: an entry is authored once per rank
/// it applies at (GECK *Perk Entry*, FO4 CK *Perk*), and each rank's entry is the total at that rank.
pub fn entry_applies_at(entry_rank: u8, held_rank: u8) -> bool {
    held_rank != 0 && entry_rank == held_rank - 1
}

/// What a load order's perks contribute to composition (PERK-DX-004), counted once at install.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PerkInstallSummary {
    pub dialect: PerkEntryPointDialect,
    pub perks: usize,
    /// Entry-point entries across every perk (`Quest` and `Ability` bodies are counted apart).
    pub entry_point_entries: usize,
    /// On a Consumed hook and resolved to value math: the entries a composition can apply.
    pub composed: usize,
    /// On a Consumed hook and held as a body its consumer reads: a leveled list on *Add Leveled List On
    /// Death*, an activate choice on *Activate*.
    pub consumed_bodies: usize,
    /// On a Consumed hook but not value math (a function or parameter shape that did not decode).
    pub skipped_undecoded: usize,
    /// On a hook that is not Consumed, by its state.
    pub pending: usize,
    pub blocked: usize,
    pub inert: usize,
    /// On a dialect with no catalog (FO4, until Phase 4) or an index the catalog has no row for.
    pub uncatalogued: usize,
    pub ability_entries: usize,
    pub quest_entries: usize,
}

impl std::fmt::Display for PerkInstallSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "perk entry points: dialect {:?}, {} perks, {} entry-point entries: {} composed, {} held as bodies \
             (leveled lists, activate choices), {} skipped (undecoded shape); \
             on other hooks {} pending / {} blocked / {} inert, {} uncatalogued; bodies {} ability + {} quest",
            self.dialect,
            self.perks,
            self.entry_point_entries,
            self.composed,
            self.consumed_bodies,
            self.skipped_undecoded,
            self.pending,
            self.blocked,
            self.inert,
            self.uncatalogued,
            self.ability_entries,
            self.quest_entries,
        )
    }
}

/// What the level-up menu reads of a `PERK` record (PERK-GATE): not the entries, the record's own fields.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PerkGateRecord {
    /// `DATA` level ("The minimum player level where this perk becomes available", FO4 CK *Perk*).
    pub level: u8,
    /// `DATA` playable: "the perk can be chosen by the player when leveling up" (CK *Perk*).
    pub playable: bool,
    /// `NNAM` "Next Perk" ("The Perk used for the next rank", FO4 CK *Perk*), `0` when absent.
    pub next_perk: u32,
    /// The record-level conditions ("Level-Up Menu Conditions", FO4 CK *Perk*).
    pub conditions: byroredux_plugin::esm::records::condition::ConditionList,
}

/// Perk entry-point entries and authored rank limits, keyed by PERK FormID.
/// `NOT_SAVED_BY_DESIGN`: re-derived from the load order every boot.
#[derive(Debug, Default, Clone)]
pub struct PerkEntryTable {
    summary: PerkInstallSummary,
    gates: HashMap<u32, Arc<PerkGateRecord>>,
    dialect: PerkEntryPointDialect,
    perks: HashMap<u32, Arc<Vec<PerkEntryPointEntry>>>,
    /// `Quest` / `Ability` entries by perk, in every game that authors them — FO4 included, whose
    /// composition table is empty.
    bodies: HashMap<u32, Arc<Vec<PerkBodyEntry>>>,
    rank_limits: HashMap<u32, u8>,
    /// #6619 — the profile's `add_perk_raises_rank` row, read once here. A
    /// game with no composed entries (FO4) still has the rank rule.
    add_raises_rank: bool,
}

impl Resource for PerkEntryTable {}

impl PerkEntryTable {
    /// Fold `index.perks` into composition entries and rank limits. Entries
    /// whose function is not value math, or whose parameters did not decode,
    /// are left out of the composition table but retain their rank limit.
    pub fn from_index(index: &EsmIndex) -> Self {
        // #5921 — the numbering is the character profile's row, not a game
        // match.
        let dialect = index.character_rules.perk_entry_points();
        let add_raises_rank = index.character_rules.add_perk_raises_rank();
        let rank_limits = index
            .perks
            .iter()
            .map(|(&form_id, perk)| (form_id, perk.num_ranks))
            .collect();
        let gates: HashMap<u32, Arc<PerkGateRecord>> = index
            .perks
            .iter()
            .map(|(&form_id, perk)| {
                let gate = PerkGateRecord {
                    level: perk.level,
                    playable: perk.playable,
                    next_perk: perk.next_perk,
                    conditions: perk.conditions.clone(),
                };
                (form_id, Arc::new(gate))
            })
            .collect();
        let mut bodies = HashMap::new();
        for (&form_id, perk) in &index.perks {
            let entries: Vec<PerkBodyEntry> = perk
                .entries
                .iter()
                .filter_map(|entry| {
                    let kind = match entry.body {
                        PerkEntryBody::Ability { spell_form_id } => PerkBodyKind::Ability { spell: spell_form_id },
                        PerkEntryBody::Quest { quest_form_id, stage } => {
                            PerkBodyKind::Quest { quest: quest_form_id, stage }
                        }
                        PerkEntryBody::EntryPoint {
                            entry_point_index,
                            function: 8,
                            function_data: PerkFunctionData::FormId(list),
                            ..
                        } => PerkBodyKind::LeveledList { entry_point: entry_point_index, list },
                        PerkEntryBody::EntryPoint {
                            entry_point_index,
                            function: 9,
                            ref function_data,
                            ref details,
                            ..
                        } => PerkBodyKind::ActivateChoice {
                            entry_point: entry_point_index,
                            choice: Arc::new(PerkActivateChoice::from_entry(entry.priority, function_data, details)),
                        },
                        PerkEntryBody::EntryPoint { .. } => return None,
                    };
                    Some(PerkBodyEntry { rank: entry.rank, kind, tabs: entry.condition_tabs.clone() })
                })
                .collect();
            if !entries.is_empty() {
                bodies.insert(form_id, Arc::new(entries));
            }
        }
        let mut summary = PerkInstallSummary { dialect, perks: index.perks.len(), ..Default::default() };
        for perk in index.perks.values() {
            for entry in &perk.entries {
                match &entry.body {
                    PerkEntryBody::Ability { .. } => summary.ability_entries += 1,
                    PerkEntryBody::Quest { .. } => summary.quest_entries += 1,
                    PerkEntryBody::EntryPoint { entry_point_index, function, function_data, .. } => {
                        summary.entry_point_entries += 1;
                        match hook(dialect, *entry_point_index).map(|row| row.state) {
                            None => summary.uncatalogued += 1,
                            Some(HookState::Consumed { .. }) => {
                                if resolve_op(index, dialect, *entry_point_index, *function, function_data).is_some() {
                                    summary.composed += 1;
                                } else if is_consumed_body(dialect, *entry_point_index, *function, function_data) {
                                    summary.consumed_bodies += 1;
                                } else {
                                    summary.skipped_undecoded += 1;
                                }
                            }
                            Some(HookState::Pending { .. }) => summary.pending += 1,
                            Some(HookState::Blocked { .. }) => summary.blocked += 1,
                            Some(HookState::Inert { .. }) => summary.inert += 1,
                        }
                    }
                }
            }
        }
        if dialect == PerkEntryPointDialect::None {
            return Self {
                summary,
                dialect,
                perks: HashMap::new(),
                gates,
                bodies,
                rank_limits,
                add_raises_rank,
            };
        }
        let mut perks = HashMap::new();
        for (&form_id, perk) in &index.perks {
            let mut entries = Vec::new();
            for entry in &perk.entries {
                let PerkEntryBody::EntryPoint {
                    entry_point_index,
                    function,
                    function_data,
                    details,
                    ..
                } = &entry.body
                else {
                    continue;
                };
                let Some(op) =
                    resolve_op(index, dialect, *entry_point_index, *function, function_data)
                else {
                    continue;
                };
                entries.push(PerkEntryPointEntry {
                    rank: entry.rank,
                    priority: entry.priority,
                    entry_point: *entry_point_index,
                    op,
                    entry_id: details.entry_id,
                    tabs: entry.condition_tabs.clone(),
                });
            }
            if !entries.is_empty() {
                perks.insert(form_id, Arc::new(entries));
            }
        }
        Self {
            summary,
            dialect,
            perks,
            gates,
            bodies,
            rank_limits,
            add_raises_rank,
        }
    }

    /// What this load order's perks contribute (PERK-DX-004).
    pub fn summary(&self) -> &PerkInstallSummary {
        &self.summary
    }

    /// The level-up fields of one `PERK` record. `None` means the FormID is not a known PERK.
    pub fn gate(&self, perk_form_id: u32) -> Option<&PerkGateRecord> {
        self.gates.get(&perk_form_id).map(|gate| gate.as_ref())
    }

    /// The `Quest` / `Ability` entries of one perk, if it authors any.
    pub fn bodies(&self, perk_form_id: u32) -> Option<&[PerkBodyEntry]> {
        self.bodies.get(&perk_form_id).map(|entries| entries.as_slice())
    }

    /// The entry-point numbering the table was folded under.
    pub fn dialect(&self) -> PerkEntryPointDialect {
        self.dialect
    }

    pub fn len(&self) -> usize {
        self.perks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.perks.is_empty()
    }

    /// The entries of one perk, if it contributes any.
    pub fn entries(&self, perk_form_id: u32) -> Option<&[PerkEntryPointEntry]> {
        self.perks.get(&perk_form_id).map(|entries| entries.as_slice())
    }

    /// The authored maximum rank for a PERK record, including perks with no
    /// value-math entries. `None` means the FormID is not a known PERK.
    pub fn num_ranks(&self, perk_form_id: u32) -> Option<u8> {
        self.rank_limits.get(&perk_form_id).copied()
    }

    /// The rank cap a scripted `AddPerk` raises a held perk towards (#6619).
    /// `None` when it must not raise: the game's sources do not say it does,
    /// or the FormID is not a known PERK, so there is no Num Ranks to honour.
    pub fn add_perk_rank_cap(&self, perk_form_id: u32) -> Option<u8> {
        if self.add_raises_rank {
            self.num_ranks(perk_form_id)
        } else {
            None
        }
    }
}

/// The scratch entity an attacker's weapon base form is lent to, so weapon-tab conditions have a
/// subject. Created once at boot by [`install_weapon_subject`]. `NOT_SAVED_BY_DESIGN`.
#[derive(Debug, Clone, Copy)]
pub struct WeaponSubject(pub EntityId);

impl Resource for WeaponSubject {}

/// Create the scratch [`WeaponSubject`].
pub fn install_weapon_subject(world: &mut World) {
    world.register::<crate::scene::SceneAliasCandidate>();
    let subject = world.spawn();
    world.insert_resource(WeaponSubject(subject));
}

/// Run `f` with `subject` standing for `base_form` in conditions, then take the loan back: a
/// `SceneAliasCandidate` left on a scratch entity would be a standing, placeless alias candidate for
/// `refresh_scene_actor_bindings`, which checks no liveness or position (#6571). No two compositions
/// may lend one subject at once: every lender today runs in an exclusive system or a console command,
/// so none overlaps another. The caller must hold no storage guard.
pub(crate) fn lend_base_form<R>(world: &World, subject: EntityId, base_form: u32, f: impl FnOnce() -> R) -> R {
    if let Some(mut candidates) = world.query_mut::<crate::scene::SceneAliasCandidate>() {
        candidates.insert(
            subject,
            crate::scene::SceneAliasCandidate { base_form_id: base_form, ..Default::default() },
        );
    }
    let result = f();
    if let Some(mut candidates) = world.query_mut::<crate::scene::SceneAliasCandidate>() {
        candidates.remove(subject);
    }
    result
}

/// Each weapon base's skill, an actor-value code (`ItemKind::Weapon`'s `skill_actor_value`). Empty on
/// games whose weapon decode has no skill. `NOT_SAVED_BY_DESIGN`: re-derived from the load order every
/// boot.
#[derive(Debug, Default, Clone)]
pub struct WeaponSkillTable(HashMap<u32, u32>);

impl Resource for WeaponSkillTable {}

impl WeaponSkillTable {
    /// The skill of the weapon base `form_id`, if the table knows it.
    pub fn skill(&self, form_id: u32) -> Option<u32> {
        self.0.get(&form_id).copied()
    }

    fn from_index(index: &EsmIndex) -> Self {
        Self(
            index
                .items
                .iter()
                .filter_map(|(&form_id, item)| match item.kind {
                    ItemKind::Weapon { skill_actor_value: Some(skill), .. } => Some((form_id, skill)),
                    _ => None,
                })
                .collect(),
        )
    }
}

/// Run `f` with `weapon` as a condition subject; `None` when the caller has no weapon form or the world has no
/// scratch subject.
fn with_weapon_subject<R>(world: &World, weapon: Option<u32>, f: impl FnOnce(Option<EntityId>) -> R) -> R {
    let subject = world.try_resource::<WeaponSubject>().map(|subject| subject.0);
    match (subject, weapon) {
        (Some(subject), Some(weapon)) => lend_base_form(world, subject, weapon, || f(Some(subject))),
        _ => f(None),
    }
}

/// Run `f` with `attacker`'s weapon as a condition subject; `None` when it has no weapon form.
fn with_attacker_weapon<R>(world: &World, attacker: EntityId, f: impl FnOnce(Option<EntityId>) -> R) -> R {
    with_weapon_subject(world, crate::condition::attacking_weapon(world, attacker), f)
}

/// Whether a non-value entry is a body the consumer of its hook reads: `Add Leveled List` (function 8) on the
/// dialect's *Add Leveled List On Death* hook, `Add Activate Choice` (function 9) on its *Activate* hook.
fn is_consumed_body(dialect: PerkEntryPointDialect, entry_point: u8, function: u8, data: &PerkFunctionData) -> bool {
    let on = |calculation: PerkCalculation| calculation.hook(dialect) == Some(entry_point);
    match function {
        8 => matches!(data, PerkFunctionData::FormId(_)) && on(PerkCalculation::DeathLeveledList),
        9 => on(PerkCalculation::Activate),
        _ => false,
    }
}

/// FNV hooks whose function 1 subtracts (`epftSubtract` in xEdit).
fn is_subtract_hook(dialect: PerkEntryPointDialect, entry_point: u8) -> bool {
    dialect == PerkEntryPointDialect::Fallout3NV && matches!(entry_point, 53 | 56 | 58)
}

fn resolve_op(
    index: &EsmIndex,
    dialect: PerkEntryPointDialect,
    entry_point: u8,
    function: u8,
    data: &PerkFunctionData,
) -> Option<PerkOp> {
    let av = |actor_value: u32| {
        index.resolve_actor_value(if dialect.actor_value_is_form_id() {
            ActorValueRef::Form(actor_value)
        } else {
            ActorValueRef::Index(actor_value)
        })
    };
    // PERK-DIA-003: the dialect says which functions are value math.
    if !dialect.has_value_function(function) {
        return None;
    }
    Some(match (function, data) {
        (1, PerkFunctionData::Float(x)) if is_subtract_hook(dialect, entry_point) => {
            PerkOp::Subtract(*x)
        }
        (1, PerkFunctionData::Float(x)) => PerkOp::Set(*x),
        (2, PerkFunctionData::Float(x)) => PerkOp::Add(*x),
        (3, PerkFunctionData::Float(x)) => PerkOp::Multiply(*x),
        (4, PerkFunctionData::Range { min, max }) => PerkOp::AddRange {
            min: *min,
            max: *max,
        },
        (5, PerkFunctionData::ActorValueMult { actor_value, mult }) => PerkOp::AddAvMult {
            avif: av(*actor_value),
            mult: *mult,
        },
        (6, _) => PerkOp::Absolute,
        (7, _) => PerkOp::NegativeAbsolute,
        (12, PerkFunctionData::ActorValueMult { actor_value, mult }) => {
            PerkOp::SetToAvMult {
                avif: av(*actor_value),
                mult: *mult,
            }
        }
        (13, PerkFunctionData::ActorValueMult { actor_value, mult }) => {
            PerkOp::MultiplyAvMult {
                avif: av(*actor_value),
                mult: *mult,
            }
        }
        (14, PerkFunctionData::ActorValueMult { actor_value, mult }) => {
            PerkOp::MultiplyOnePlusAvMult {
                avif: av(*actor_value),
                mult: *mult,
            }
        }
        _ => return None,
    })
}

/// The damage `attacker` deals `target` once the attacker's perks have had
/// their say.
///
/// FO3/FNV have one hook, `Calculate Weapon Damage` (0), and so does Fallout 4,
/// `Mod Weapon Attack Damage` (35; index 0 is `Mod Breath Timer` there). Skyrim has
/// two that both act on a strike: `Mod Attack Damage` (35), "applied to the base
/// weapon damage", and `Calculate Weapon Damage` (0), the "projected damage to a
/// target"; they are composed in that order — the CK describes them but does
/// not pin their relative order, and vanilla's 58 `Mod Attack Damage` against
/// 9 `Calculate Weapon Damage` entries are all multiplicative, where order
/// among them is immaterial. The dialect's hooks come from [`PerkCalculation`]
/// (PERK-DIA-002). The weapon tab (1) is the attacker's weapon where it has a
/// form (PERK-SUB-002) and the target is tab 2. Games without a table return `base`.
pub fn compose_outgoing_damage(
    world: &World,
    attacker: EntityId,
    target: EntityId,
    base: f32,
) -> f32 {
    if loaded_dialect(world) == PerkEntryPointDialect::None {
        return base;
    }
    with_attacker_weapon(world, attacker, |weapon| {
        let subjects = [weapon, Some(target)];
        let modded = compose_calculation(world, attacker, PerkCalculation::WeaponDamage, base, &subjects);
        compose_calculation(world, attacker, PerkCalculation::ProjectedWeaponDamage, modded, &subjects)
    })
}

/// The Damage Threshold `target` holds against `attacker`'s strike once both
/// sides' perks have had their say (FNV, M47.2): `Modify Damage Threshold
/// (defender)` (56) on the target's perks — the GECK's "run when the player is
/// hit; modifies the DT of the player" — then `(attacker)` (58) on the
/// attacker's, "run when an enemy is hit; modifies the DT of the enemy". Both
/// hooks carry three tabs: the perk owner, then xEdit FNV's `epcWeaponTarget`,
/// 1 the weapon and 2 the target. The weapon on both is the attacker's
/// (PERK-SUB-002). Hook 58's target is the actor hit. Hook 56's owner is the actor
/// hit, so its target is the attacker: its only authored tab-2 conditions are
/// Stonewall's and Hit the Deck's `IsWeaponSkillType`, and their descriptions say
/// "against all Melee Weapons and Unarmed attacks" and "against any and all
/// Explosives", the attack and not the defender's own weapon.
/// Games without a table return `base`.
pub fn compose_damage_threshold(
    world: &World,
    attacker: EntityId,
    target: EntityId,
    base: f32,
) -> f32 {
    let dialect = world
        .try_resource::<PerkEntryTable>()
        .map_or(PerkEntryPointDialect::None, |table| table.dialect());
    if dialect != PerkEntryPointDialect::Fallout3NV {
        return base;
    }
    with_attacker_weapon(world, attacker, |weapon| {
        let defended = compose_entry_point(
            world,
            target,
            fnv::MODIFY_DAMAGE_THRESHOLD_DEFENDER,
            base,
            &[weapon, Some(attacker)],
        );
        compose_entry_point(
            world,
            attacker,
            fnv::MODIFY_DAMAGE_THRESHOLD_ATTACKER,
            defended,
            &[weapon, Some(target)],
        )
    })
}

/// `actor`'s carry capacity (M47.2 encumbrance): its CarryWeight `base`
/// through the Get Max Carry Weight entry point (FO3 / FNV 22, Skyrim 10).
pub fn compose_max_carry_weight(world: &World, actor: EntityId, base: f32) -> f32 {
    compose_calculation(world, actor, PerkCalculation::MaxCarryWeight, base, &[None, None])
}

/// M65 (SNK-PERK-003) — whether `actor`'s perks make the detection value ignore its running (Silent Running): the
/// *Ignore Running During Detection* hook composed from 0, non-zero meaning ignore.
pub fn ignores_running_during_detection(world: &World, actor: EntityId) -> bool {
    compose_calculation(world, actor, PerkCalculation::IgnoreRunningDuringDetection, 0.0, &[None, None]) != 0.0
}

/// #8144 — whether `actor`'s perks grant another pick attempt on a broken lock (Infiltrator; FO3 / FNV
/// *Ignore Broken Lock*, 32), a flag composed from 0.
pub fn ignores_broken_lock(world: &World, actor: EntityId) -> bool {
    compose_calculation(world, actor, PerkCalculation::IgnoreBrokenLock, 0.0, &[]) != 0.0
}

/// #8144 — whether `actor`'s perks grant another hack attempt on a locked-out terminal (Computer Whiz; FO3 /
/// FNV *Ignore Locked Terminal*, 20), a flag composed from 0.
pub fn ignores_locked_terminal(world: &World, actor: EntityId) -> bool {
    compose_calculation(world, actor, PerkCalculation::IgnoreLockedTerminal, 0.0, &[]) != 0.0
}

/// M65 (SNK-PERK-005) — `attacker`'s sneak-attack multiplier on `target`: `base` (the weapon class's) through
/// *Mod Sneak Attack Mult*, its tabs the attacking weapon and the target (`SkyrimSE.exe` `0x1407f1b69`).
pub fn compose_sneak_attack_mult(world: &World, attacker: EntityId, target: EntityId, base: f32) -> f32 {
    with_attacker_weapon(world, attacker, |weapon| {
        compose_calculation(world, attacker, PerkCalculation::SneakAttackMult, base, &[weapon, Some(target)])
    })
}

/// M65 (SNK-PERK-004) — one of `target`'s detection hooks (47, 48, 57) over `base`, with the detector on
/// tab 1, as `SkyrimSE.exe`'s formula runs them on the detection target's perks.
pub fn compose_detection(world: &World, target: EntityId, detector: EntityId, calculation: PerkCalculation, base: f32) -> f32 {
    compose_calculation(world, target, calculation, base, &[Some(detector)])
}

/// `attacker`'s critical damage on `target`: `base` (the weapon's, or the unarmed critical) through *Calculate My
/// Critical Hit Damage*, its tabs the attacking weapon and the target.
pub fn compose_critical_damage(world: &World, attacker: EntityId, target: EntityId, base: f32) -> f32 {
    compose_critical_damage_for_weapon(world, attacker, target, crate::condition::attacking_weapon(world, attacker), base)
}

/// [`compose_critical_damage`] with an explicit weapon form on tab 1 (for a projectile or thrown copy whose weapon
/// is no longer the attacker's equipped item).
pub fn compose_critical_damage_for_weapon(
    world: &World,
    attacker: EntityId,
    target: EntityId,
    weapon: Option<u32>,
    base: f32,
) -> f32 {
    with_weapon_subject(world, weapon, |weapon| {
        compose_calculation(world, attacker, PerkCalculation::CriticalDamage, base, &[weapon, Some(target)])
    })
}

/// `attacker`'s critical hit chance on `target`, from `base` (percentage points) through *Calculate My Critical
/// Hit Chance* (FO3 / FNV hook 1) with the attacking weapon on tab 1 and the target on tab 2. Clamped to 0..=100;
/// games without the dialect return the clamped `base`.
pub fn compose_critical_chance(
    world: &World,
    attacker: EntityId,
    target: EntityId,
    weapon: Option<u32>,
    base: f32,
) -> f32 {
    let base = if base.is_finite() { base.clamp(0.0, 100.0) } else { 0.0 };
    let modified = with_weapon_subject(world, weapon, |weapon| {
        compose_calculation(world, attacker, PerkCalculation::CriticalChance, base, &[weapon, Some(target)])
    });
    if modified.is_finite() { modified.clamp(0.0, 100.0) } else { base }
}

/// The critical hit chance `defender`'s perks leave an `attacker` with, from `base` (percentage points) through
/// *Modify Enemy Critical Hit Chance* (FO3 / FNV hook 36): the defender is the perk owner, the attacker's weapon
/// is tab 1 and the attacker is tab 2 (`Dream Crusher` ×0.5). Clamped to 0..=100; games without the dialect
/// return the clamped `base`.
pub fn compose_enemy_critical_hit_chance(
    world: &World,
    defender: EntityId,
    attacker: EntityId,
    weapon: Option<u32>,
    base: f32,
) -> f32 {
    let base = if base.is_finite() { base.clamp(0.0, 100.0) } else { 0.0 };
    let modified = with_weapon_subject(world, weapon, |weapon| {
        compose_calculation(world, defender, PerkCalculation::EnemyCriticalHitChance, base, &[weapon, Some(attacker)])
    });
    if modified.is_finite() { modified.clamp(0.0, 100.0) } else { base }
}

/// The knockdown chance (a fraction in 0..=1) `actor`'s perks give an attack with `weapon` on tab 1, from `base`
/// through *Knockdown Chance* (FNV hook 52; `SuperSlam` sets 0.15 / 0.30). Clamped to 0..=1; games without the
/// dialect return the clamped `base`.
pub fn compose_knockdown_chance(world: &World, actor: EntityId, weapon: Option<u32>, base: f32) -> f32 {
    let base = if base.is_finite() { base.clamp(0.0, 1.0) } else { 0.0 };
    let modified = with_weapon_subject(world, weapon, |weapon| {
        compose_calculation(world, actor, PerkCalculation::KnockdownChance, base, &[weapon])
    });
    if modified.is_finite() { modified.clamp(0.0, 1.0) } else { base }
}

/// The chance, out of 100, that `mine` trips when `actor` comes near it. 100 without a perk.
pub fn compose_mine_trigger_chance(world: &World, actor: EntityId, mine: EntityId) -> f32 {
    compose_calculation(world, actor, PerkCalculation::MineTriggerChance, 100.0, &[Some(mine)])
}

/// The seconds one beneficial effect of a chem lasts on `actor`, from the authored `seconds`.
pub fn compose_chem_duration(world: &World, actor: EntityId, seconds: f32) -> f32 {
    compose_calculation(world, actor, PerkCalculation::ChemDuration, seconds, &[])
}

/// #8145 — the fraction that taking a drug addicts `actor`: the GECK *Addiction Formula*'s chance
/// through *Modify Addiction Chance* (FO3 / FNV 23; ChemResistant multiplies it by 0.5). The formula
/// multiplies the result by 100 for its percentage roll.
pub fn compose_addiction_chance(world: &World, actor: EntityId, chance: f32) -> f32 {
    compose_calculation(world, actor, PerkCalculation::AddictionChance, chance, &[])
}

/// The multiplier `actor`'s perks put on its running speed. 1 without one.
pub fn compose_run_speed_mult(world: &World, actor: EntityId) -> f32 {
    compose_calculation(world, actor, PerkCalculation::RunSpeed, 1.0, &[])
}

/// The multiplier `attacker`'s perks put on its attack rate with the weapon it holds. 1 without one.
pub fn compose_attack_speed_mult(world: &World, attacker: EntityId) -> f32 {
    if loaded_dialect(world) != PerkEntryPointDialect::Fallout3NV {
        return 1.0;
    }
    with_attacker_weapon(world, attacker, |weapon| {
        compose_calculation(world, attacker, PerkCalculation::AttackSpeed, 1.0, &[weapon])
    })
}

/// The radiation `actor` takes in from something it consumes that carries `rads`.
pub fn compose_radiation_consumed(world: &World, actor: EntityId, rads: f32) -> f32 {
    compose_calculation(world, actor, PerkCalculation::RadiationConsumed, rads, &[])
}

/// Whether `actor`'s perks make its light items weigh half (Pack Rat). The vanilla entry Sets the hook to 1; the
/// weight it covers is the perk's own description, not an entry value.
pub fn compose_light_items_flag(world: &World, actor: EntityId) -> bool {
    compose_calculation(world, actor, PerkCalculation::LightItems, 0.0, &[]) != 0.0
}

/// The out-of-VATS unarmed special moves a FO3 / FNV perk can teach (`docs/prd/perk-entry-points.md`
/// PERK-HOOK-014, #8140). Each is a flag hook composed from 0; the caller supplies the target for the two
/// hooks whose tab list includes the weapon and the target (xEdit `epcWeaponTarget`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnarmedSpecialMove {
    /// Forward power attack (`LegionAssault`, hook 61).
    ForwardPowerAttack,
    /// Backward power attack (`RangerTakedown`, hook 62).
    BackPowerAttack,
    /// Left power attack (`KhanTrick`, hook 65).
    LeftPowerAttack,
    /// Right power attack (`KhanTrick`, hook 66).
    RightPowerAttack,
    /// Standard attack immediately after a blocked melee/unarmed hit (`ScribeCounter`, hook 64).
    CounterAttack,
}

impl UnarmedSpecialMove {
    /// The calculation this move asks the perk composer for.
    pub fn calculation(self) -> PerkCalculation {
        match self {
            Self::ForwardPowerAttack => PerkCalculation::UnarmedForwardPowerAttack,
            Self::BackPowerAttack => PerkCalculation::UnarmedBackPowerAttack,
            Self::LeftPowerAttack => PerkCalculation::UnarmedLeftPowerAttack,
            Self::RightPowerAttack => PerkCalculation::UnarmedRightPowerAttack,
            Self::CounterAttack => PerkCalculation::UnarmedCounterAttack,
        }
    }

    /// A short name for telemetry and diagnostics.
    pub fn name(self) -> &'static str {
        match self {
            Self::ForwardPowerAttack => "forward power attack",
            Self::BackPowerAttack => "back power attack",
            Self::LeftPowerAttack => "left power attack",
            Self::RightPowerAttack => "right power attack",
            Self::CounterAttack => "counter attack",
        }
    }
}

/// Whether `actor`'s perks teach `move_` (FO3 / FNV). The flag is composed from 0, as GECK *Entry Point* says
/// ("If the value is modified to be non-zero, the player may use …"). Back and counter carry the weapon and
/// target tabs; the attacker's weapon is lent by [`with_attacker_weapon`] (bare hands are the `Fists` record).
pub fn compose_unarmed_special_move(
    world: &World,
    actor: EntityId,
    move_: UnarmedSpecialMove,
    target: Option<EntityId>,
) -> bool {
    let calculation = move_.calculation();
    let value = match move_ {
        UnarmedSpecialMove::BackPowerAttack | UnarmedSpecialMove::CounterAttack => {
            with_attacker_weapon(world, actor, |weapon| {
                compose_calculation(world, actor, calculation, 0.0, &[weapon, target])
            })
        }
        UnarmedSpecialMove::ForwardPowerAttack
        | UnarmedSpecialMove::LeftPowerAttack
        | UnarmedSpecialMove::RightPowerAttack => {
            compose_calculation(world, actor, calculation, 0.0, &[])
        }
    };
    value != 0.0
}

/// The skill points `actor` gains from reading a skill book whose base is `base` (1 in the FO3 / FNV
/// masters), through *Adjust Book Skill Points* (hook 11; `Comprehension` adds one). Games without the
/// dialect return `base`.
pub fn compose_book_skill_points(world: &World, actor: EntityId, base: f32) -> f32 {
    compose_calculation(world, actor, PerkCalculation::BookSkillPoints, base, &[])
}

/// Living Anatomy sets a player flag. The entry has no target or weapon tabs.
pub fn compose_see_enemy_health(world: &World, player: EntityId) -> bool {
    compose_calculation(world, player, PerkCalculation::SeeEnemyHealth, 0.0, &[]) != 0.0
}

/// Whether `actor`'s perks grant *Has Jury Rigging* (FO3 / FNV hook 48): a flag composed from 0 (`JuryRigging`
/// authors a Set-to-1.0 entry). Games without the dialect return false.
pub fn compose_jury_rigging(world: &World, actor: EntityId) -> bool {
    compose_calculation(world, actor, PerkCalculation::JuryRigging, 0.0, &[]) != 0.0
}

/// The condition damage `actor`'s equipped item takes for a base `damage`, through *Modify Item Damage* (FO3 /
/// FNV hook 68): `RegularMaintenance` ×0.5, `FullMaintenance` ×0.25, `BuiltToDestroy` ×1.15. Negative or
/// non-finite composed values fall back to `base`.
pub fn compose_item_damage(world: &World, actor: EntityId, base: f32) -> f32 {
    let modified = compose_calculation(world, actor, PerkCalculation::ItemDamage, base, &[]);
    if modified.is_finite() && modified >= 0.0 { modified } else { base.max(0.0) }
}

/// The percent chance (0..=100) that firing recovers an ammo item for `actor`, composed through *Modify
/// Chance for Ammo Item* (FO3 / FNV hook 57) with the attacker's equipped weapon on tab 1 (the vanilla
/// `HandLoader` / `VigilantRecycler` entries are weapon-skill conditioned). Games without the dialect return
/// `base`; the result is clamped to 0..=100.
pub fn compose_ammo_case_chance(world: &World, actor: EntityId, base: f32) -> f32 {
    let base = if base.is_finite() { base.clamp(0.0, 100.0) } else { 0.0 };
    let modified = with_attacker_weapon(world, actor, |weapon| {
        compose_calculation(world, actor, PerkCalculation::AmmoCaseChance, base, &[weapon])
    });
    if modified.is_finite() { modified.clamp(0.0, 100.0) } else { base }
}

/// Whether `actor`'s perks let the Mysterious Stranger appear at the end of a VATS sequence (FO3 / FNV hook
/// 28): a flag composed from 0. Games without the dialect return false.
pub fn compose_mysterious_stranger(world: &World, actor: EntityId) -> bool {
    compose_calculation(world, actor, PerkCalculation::MysteriousStranger, 0.0, &[]) != 0.0
}

/// Whether `actor`'s perks let Miss Fortune appear at the end of a VATS sequence (FNV hook 41): a flag composed
/// from 0. Games without the dialect return false.
pub fn compose_miss_fortune(world: &World, actor: EntityId) -> bool {
    compose_calculation(world, actor, PerkCalculation::MissFortune, 0.0, &[]) != 0.0
}

/// Whether `actor`'s perks give an Energy Weapon kill a Meltdown explosion (FNV hook 46): a flag composed from
/// 0. Games without the dialect return false.
pub fn compose_has_meltdown(world: &World, actor: EntityId) -> bool {
    compose_calculation(world, actor, PerkCalculation::HasMeltdown, 0.0, &[]) != 0.0
}

/// The chance (fraction in `[0, 1]`) that a VATS helper appears for `actor` at the end of a sequence, from
/// `base` (`fVATSStrangerOdds`, 0.1) through *VATS HelperChance* (FNV hook 67; Friendly Help ×2). Clamped to
/// `[0, 1]`; games without the dialect return `base` clamped.
pub fn compose_vats_helper_chance(world: &World, actor: EntityId, base: f32) -> f32 {
    let base = if base.is_finite() { base.clamp(0.0, 1.0) } else { 0.0 };
    let modified = compose_calculation(world, actor, PerkCalculation::VatsHelperChance, base, &[]);
    if modified.is_finite() { modified.clamp(0.0, 1.0) } else { base }
}

/// The player's gun spread, from `base` through *Calculate Gun Spread* (FNV hook 34) with the equipped weapon on
/// tab 1. Negative or non-finite results fall back to the non-negative base; `NVSteadyChemPerk`'s Set 0.0 is kept.
pub fn compose_gun_spread(world: &World, actor: EntityId, base: f32) -> f32 {
    let base = if base.is_finite() { base.max(0.0) } else { 0.0 };
    let modified = with_attacker_weapon(world, actor, |weapon| {
        compose_calculation(world, actor, PerkCalculation::GunSpread, base, &[weapon])
    });
    if modified.is_finite() { modified.max(0.0) } else { base }
}

/// The composed reload-speed multiplier for `actor` (FNV hook 37, *Reload Speed*), positive; `1.0` without one.
pub fn compose_reload_speed(world: &World, actor: EntityId, base: f32) -> f32 {
    compose_weapon_speed_multiplier(world, actor, PerkCalculation::ReloadSpeed, base)
}

/// The composed equip-speed multiplier for `actor` (FNV hook 38, *Equip Speed*), positive; `1.0` without one.
pub fn compose_equip_speed(world: &World, actor: EntityId, base: f32) -> f32 {
    compose_weapon_speed_multiplier(world, actor, PerkCalculation::EquipSpeed, base)
}

/// The composed aiming-movement multiplier for `actor` (FNV hook 54, *Modify Aiming Move Speed*), positive;
/// `1.0` without one. The caller floors it at 1 where the spread formula's movement divisor demands it.
pub fn compose_aiming_move_speed(world: &World, actor: EntityId, base: f32) -> f32 {
    compose_weapon_speed_multiplier(world, actor, PerkCalculation::AimingMoveSpeed, base)
}

/// The throwing velocity for `actor` from the projectile's authored `base` speed through *Modify Throwing
/// Velocity* (FNV hook 59) with the equipped weapon on tab 1 (`HeaveHo` ×1.5, `LooseCannon` ×0.75 on its
/// weapon list). A non-finite or non-positive result falls back to `base`.
pub fn compose_throwing_velocity(world: &World, actor: EntityId, base: f32) -> f32 {
    let base = if base.is_finite() && base >= 0.0 { base } else { 0.0 };
    let modified = with_attacker_weapon(world, actor, |weapon| {
        compose_calculation(world, actor, PerkCalculation::ThrowingVelocity, base, &[weapon])
    });
    if modified.is_finite() && modified > 0.0 { modified } else { base }
}

/// The explosion radius from `base` through *Adjust Explosion Radius* (FNV hook 72) for `actor`, with `weapon`
/// on tab 1 (the launcher the shot came from; `None` when it has no form). The caller supplies the weapon
/// explicitly because a thrown weapon may have just left the inventory. Non-finite or negative results fall back
/// to `base`.
pub fn compose_explosion_radius(world: &World, actor: EntityId, weapon: Option<u32>, base: f32) -> f32 {
    let base = if base.is_finite() { base.max(0.0) } else { 0.0 };
    let modified = with_weapon_subject(world, weapon, |subject| {
        compose_calculation(world, actor, PerkCalculation::ExplosionRadius, base, &[subject])
    });
    if modified.is_finite() { modified.max(0.0) } else { base }
}

fn compose_weapon_speed_multiplier(
    world: &World,
    actor: EntityId,
    calculation: PerkCalculation,
    base: f32,
) -> f32 {
    let base = if base.is_finite() && base > 0.0 { base } else { 1.0 };
    let modified = with_attacker_weapon(world, actor, |weapon| {
        compose_calculation(world, actor, calculation, base, &[weapon])
    });
    if modified.is_finite() && modified > 0.0 { modified } else { base }
}

/// The weapon's Strength requirement, from `base` through *Modify Weapon Strength Req* (FNV hook 53), whose
/// function 1 subtracts (`WeaponHandling` −2). Non-negative; the weapon is tab 1.
pub fn compose_weapon_strength_req(world: &World, actor: EntityId, base: f32) -> f32 {
    let base = if base.is_finite() { base.max(0.0) } else { 0.0 };
    let modified = with_attacker_weapon(world, actor, |weapon| {
        compose_calculation(world, actor, PerkCalculation::WeaponStrengthReq, base, &[weapon])
    });
    if modified.is_finite() { modified.max(0.0) } else { base }
}

/// Whether `actor`'s perks allow a paralyzing-palm VATS strike (FO3 / FNV hook 29, `ParalyzingPalm`), a flag
/// composed from 0. A true answer still needs an unarmed attack and the `fVATSParalyzePalmChance` roll.
pub fn compose_paralyzing_palm(world: &World, actor: EntityId) -> bool {
    compose_calculation(world, actor, PerkCalculation::ParalyzingPalm, 0.0, &[]) != 0.0
}

/// Whether `actor` holds a perk that grants VATS Concentrated Fire (FO3 / FNV entry point 33,
/// `Has Concentrated Fire`): the hook is a flag, composed from 0 so a perk that Sets it to 1 makes
/// it true. Vanilla's `ConcentratedFire` authors a single unconditional Set 1.0 at rank 0 in both
/// masters. Games with no FO3/FNV dialect never have it (#6422).
pub fn has_concentrated_fire(world: &World, actor: EntityId) -> bool {
    compose_calculation(world, actor, PerkCalculation::ConcentratedFire, 0.0, &[None, None]) > 0.5
}

/// The action points a VATS sequence that killed `victim` restores for `player` (PERK-HOOK-004): hook 35 composed
/// from a base of 0, with the player's weapon and the slain target as its tabs. `0` without the hook or a perk.
pub fn compose_player_kill_ap_reward(world: &World, player: EntityId, victim: EntityId) -> f32 {
    with_attacker_weapon(world, player, |weapon| {
        compose_calculation(world, player, PerkCalculation::PlayerKillApReward, 0.0, &[weapon, Some(victim)])
    })
}

/// The chance, in percent, of the VATS shot `player` queues at `target`, once the player's perks have had their say
/// (FO3 / FNV *Calculate To Hit Chance*, hook 8; §10 Q6): the GECK runs it "when the player queues a shot in VATS", and
/// vanilla authors only multipliers on it (Gunslinger, Commando, Sniper ×1.25, Fast Shot ×0.8, Trigger Discipline
/// ×1.2). Tab 1 is the weapon and tab 2 the target (xEdit FNV `epcWeaponTarget`). The caller owns the cap
/// (`fVATSMaxChance`): composing can push a chance past it. `chance` where the dialect has no such hook.
pub fn compose_vats_hit_chance(world: &World, player: EntityId, target: EntityId, chance: f32) -> f32 {
    with_attacker_weapon(world, player, |weapon| {
        compose_calculation(world, player, PerkCalculation::VatsHitChance, chance, &[weapon, Some(target)])
    })
}

/// Compose the AP cost of one queued attack or the AP restored per second.
/// Both hooks take the equipped weapon as their first subject.
pub fn compose_action_points(world: &World, player: EntityId, calculation: PerkCalculation, base: f32) -> f32 {
    with_attacker_weapon(world, player, |weapon| {
        let adjusted = compose_calculation(world, player, calculation, base, &[weapon]);
        if adjusted.is_finite() { adjusted.max(0.0) } else { base }
    })
}

/// Each perk's entries, by perk FormID: the snapshot [`compose_death_leveled_lists`] takes before releasing the
/// perk table.
type PerkBodies = Vec<(u32, Vec<PerkBodyEntry>)>;

/// The leveled lists `killer`'s perks add to `victim` on its death (PERK-HOOK-006): each `Add Leveled List`
/// entry on the dialect's *Add Leveled List On Death* hook, at the rank held, whose condition tabs pass with the
/// victim as the Target subject (tab 1: xEdit FNV `epcTarget`). In perk order, one row per entry. Empty when the
/// world has no perk table or the dialect has no such hook.
pub fn compose_death_leveled_lists(world: &World, killer: EntityId, victim: EntityId) -> Vec<u32> {
    let (hook, held, bodies): (u8, Vec<(u32, u8)>, PerkBodies) = {
        let Some(table) = world.try_resource::<PerkEntryTable>() else {
            return Vec::new();
        };
        let Some(hook) = PerkCalculation::DeathLeveledList.hook(table.dialect()) else {
            return Vec::new();
        };
        let Some(perks) = world.get::<Perks>(killer) else {
            return Vec::new();
        };
        let held: Vec<(u32, u8)> = perks.entries.iter().map(|perk| (perk.perk_form_id, perk.rank)).collect();
        let bodies = held
            .iter()
            .filter_map(|(perk, _)| table.bodies(*perk).map(|entries| (*perk, entries.to_vec())))
            .collect();
        (hook, held, bodies)
    };
    let mut lists = Vec::new();
    for (perk, entries) in bodies {
        let rank = held.iter().find(|(held_perk, _)| *held_perk == perk).map_or(0, |(_, rank)| *rank);
        for entry in entries {
            let PerkBodyKind::LeveledList { entry_point, list } = entry.kind else {
                continue;
            };
            if entry_point == hook
                && entry_applies_at(entry.rank, rank)
                && tabs_pass(world, killer, &entry.tabs, &[Some(victim)])
            {
                lists.push(list);
            }
        }
    }
    lists
}

/// Install the [`PerkEntryTable`] for a load order. Returns the number of
/// perks that contribute value-math entries.
pub fn install_perk_entry_points(world: &mut World, index: &EsmIndex) -> usize {
    let table = PerkEntryTable::from_index(index);
    let count = table.len();
    world.insert_resource(table);
    world.insert_resource(WeaponSkillTable::from_index(index));
    // #8142 — `GetWeaponAnimType` (condition 108) reads this for the Run 'n Gun condition tab; install it with
    // the composition table so a caller that only installs perks still composes it.
    world.insert_resource(crate::obscript_state::WeaponAnimTypes::from_index(index));
    count
}

/// The composition order of an entry in `dialect`: ascending priority, or descending where the dialect says so
/// ([`PerkEntryPointDialect::composes_descending_priority`], Fallout 4), ties in the order the actor's perks
/// (`perk_order`) and then the record's entries (`entry_order`) were authored. Sorted ascending by this key.
/// See the module docs on why the direction is the dialect's.
pub fn compose_order_key(
    dialect: PerkEntryPointDialect,
    priority: u8,
    perk_order: usize,
    entry_order: usize,
) -> (u8, usize, usize) {
    let rank = if dialect.composes_descending_priority() { u8::MAX - priority } else { priority };
    (rank, perk_order, entry_order)
}

/// An entry that applied during a composition — for the debug console and
/// tests.
#[derive(Debug, Clone, PartialEq)]
pub struct AppliedPerkEntry {
    pub perk: u32,
    pub entry_point: u8,
    pub op: PerkOp,
    /// The entry's `EPFB` id, if it has one (PERK-HOOK-008).
    pub entry_id: Option<u16>,
    /// The running value after this entry.
    pub value: f32,
}

/// Why a held entry on the composed hook did not apply (PERK-DX-003). The first two are the §3.2 classes of
/// an entry on a Consumed hook that is not **Fireable** at this call site; the rest are the ordinary reasons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// The entry is authored for another rank than the one held (zero-based rank).
    WrongRank { authored: u8, held: u8 },
    /// §3.2 **Subject-gated**: a conditioned tab has no subject at this call site (`tab` is the `PRKC` tab).
    SubjectGated { tab: i8 },
    /// §3.2 **Unmodelled**: a condition function the M47.1 evaluator does not model (the CTDA function index).
    Unmodelled { function_index: u32 },
    /// Fireable, and its conditions evaluated false for this owner and these subjects.
    ConditionsNotMet,
}

/// A held entry on the composed hook that did not apply.
#[derive(Debug, Clone, PartialEq)]
pub struct SkippedPerkEntry {
    pub perk: u32,
    pub entry_point: u8,
    pub op: PerkOp,
    pub reason: SkipReason,
}

/// A composed value and the entries that produced it.
#[derive(Debug, Clone, PartialEq)]
pub struct PerkComposition {
    pub value: f32,
    pub applied: Vec<AppliedPerkEntry>,
    /// The owner's other entries on this hook, and why each did not apply.
    pub skipped: Vec<SkippedPerkEntry>,
}

/// Compose `base` with every entry `owner`'s perks contribute to `entry_point`.
///
/// `tab_subjects[k - 1]` is the entity the conditions of `PRKC` tab `k` run on
/// (`k >= 1`; tab 0 is `owner`). A tab with conditions and no subject fails.
/// Returns `base` unchanged when no [`PerkEntryTable`] is installed, the owner
/// holds no perks, or nothing applies.
pub fn compose_entry_point(
    world: &World,
    owner: EntityId,
    entry_point: u8,
    base: f32,
    tab_subjects: &[Option<EntityId>],
) -> f32 {
    let composition = compose_entry_point_traced(world, owner, entry_point, base, tab_subjects);
    report_applied_fragments(world, owner, &composition.applied);
    composition.value
}

/// PERK-HOOK-008 — a composition that applies an entry whose `EPFB` id has a bound fragment reports the run, so
/// [`crate::perk_fragment_system`] runs it: the CK's "Value entries: Run whenever conditions are met" (FO4 CK
/// *Perk Fragments*). A value entry has no activated reference, so the run has no target. The diagnostic
/// [`compose_entry_point_traced`] never reports: `perk.compose` must not run a perk's script.
fn report_applied_fragments(world: &World, owner: EntityId, applied: &[AppliedPerkEntry]) {
    if !applied.iter().any(|entry| entry.entry_id.is_some()) {
        return;
    }
    let Some(owner_form) = crate::condition::entity_global_form_id(world, owner) else {
        return;
    };
    let Some(fragments) = world.try_resource::<crate::PerkFragments>() else {
        return;
    };
    let runs: Vec<crate::PerkEntryRun> = applied
        .iter()
        .filter_map(|entry| {
            let id = u32::from(entry.entry_id?);
            let set = fragments.get(entry.perk)?;
            set.fragments
                .iter()
                .any(|(on, _, _)| on.0 == id)
                .then_some(crate::PerkEntryRun { perk: entry.perk, entry: id, owner: owner_form, target: None })
        })
        .collect();
    drop(fragments);
    for run in runs {
        crate::report_perk_entry(world, run);
    }
}

/// [`compose_entry_point`] with the applied entries reported.
pub fn compose_entry_point_traced(
    world: &World,
    owner: EntityId,
    entry_point: u8,
    base: f32,
    tab_subjects: &[Option<EntityId>],
) -> PerkComposition {
    let mut composition = PerkComposition {
        value: base,
        applied: Vec::new(),
        skipped: Vec::new(),
    };
    // Snapshot everything the walk needs, then let every guard go: the
    // condition evaluator below takes arbitrary component and resource locks.
    let held: Vec<(u32, u8)> = match world.get::<Perks>(owner) {
        Some(perks) => perks
            .entries
            .iter()
            .map(|perk| (perk.perk_form_id, perk.rank))
            .collect(),
        None => return composition,
    };
    if held.is_empty() {
        return composition;
    }
    let mut due: Vec<((u8, usize, usize), u32, PerkEntryPointEntry)> = Vec::new();
    let mut wrong_rank: Vec<SkippedPerkEntry> = Vec::new();
    {
        let Some(table) = world.try_resource::<PerkEntryTable>() else {
            return composition;
        };
        let dialect = table.dialect();
        for (perk_order, (perk, rank)) in held.iter().enumerate() {
            let Some(entries) = table.perks.get(perk) else {
                continue;
            };
            for (entry_order, entry) in entries.iter().enumerate() {
                // `Perks` ranks are one-based; `PRKE` ranks are zero-based.
                if entry.entry_point != entry_point {
                    continue;
                }
                if entry_applies_at(entry.rank, *rank) {
                    due.push((
                        compose_order_key(dialect, entry.priority, perk_order, entry_order),
                        *perk,
                        entry.clone(),
                    ));
                } else {
                    wrong_rank.push(SkippedPerkEntry {
                        perk: *perk,
                        entry_point,
                        op: entry.op.clone(),
                        reason: SkipReason::WrongRank { authored: entry.rank, held: *rank },
                    });
                }
            }
        }
    }
    due.sort_by_key(|(key, _, _)| *key);

    for (_, perk, entry) in due {
        match tabs_verdict(world, owner, &entry.tabs, tab_subjects) {
            TabVerdict::Pass => {}
            failed => {
                composition.skipped.push(SkippedPerkEntry {
                    perk,
                    entry_point,
                    op: entry.op,
                    reason: match failed {
                        TabVerdict::SubjectGated { tab } => SkipReason::SubjectGated { tab },
                        TabVerdict::Unmodelled { function_index } => SkipReason::Unmodelled { function_index },
                        _ => SkipReason::ConditionsNotMet,
                    },
                });
                continue;
            }
        }
        composition.value = apply_op(world, owner, &entry.op, composition.value);
        composition.applied.push(AppliedPerkEntry {
            perk,
            entry_point,
            op: entry.op,
            entry_id: entry.entry_id,
            value: composition.value,
        });
    }
    composition.skipped.extend(wrong_rank);
    composition
}

/// How one entry's condition tabs came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TabVerdict {
    Pass,
    /// A conditioned tab has no subject (§3.2 **Subject-gated**).
    SubjectGated { tab: i8 },
    /// A condition the evaluator cannot model (§3.2 **Unmodelled**).
    Unmodelled { function_index: u32 },
    /// Every subject is supplied and every condition modelled, and the conditions are false.
    Failed,
}

/// Every condition tab passes against the subject it runs on.
fn tabs_pass(
    world: &World,
    owner: EntityId,
    tabs: &[PerkConditionTab],
    tab_subjects: &[Option<EntityId>],
) -> bool {
    tabs_verdict(world, owner, tabs, tab_subjects) == TabVerdict::Pass
}

/// [`tabs_pass`] with the reason it did not: the first tab that fails decides.
fn tabs_verdict(
    world: &World,
    owner: EntityId,
    tabs: &[PerkConditionTab],
    tab_subjects: &[Option<EntityId>],
) -> TabVerdict {
    for tab in tabs {
        if tab.conditions.is_empty() {
            continue;
        }
        // A condition the evaluator cannot model reads as 0.0, which many
        // comparisons satisfy; an entry gated on one must not fire on it
        // (the same fail-closed rule the Story Manager walk applies, #5380).
        if let Some(condition) = tab.conditions.iter().find(|condition| !crate::condition::is_modeled(world, condition)) {
            return TabVerdict::Unmodelled { function_index: condition.function_index };
        }
        let subject = match usize::try_from(tab.tab) {
            Ok(0) => Some(owner),
            Ok(k) => tab_subjects.get(k - 1).copied().flatten(),
            Err(_) => None,
        };
        let Some(subject) = subject else {
            return TabVerdict::SubjectGated { tab: tab.tab };
        };
        let mut context = ConditionContext::for_subject(subject);
        context.target = Some(owner);
        if !evaluate(&tab.conditions, world, &context) {
            return TabVerdict::Failed;
        }
    }
    TabVerdict::Pass
}

fn av_value(world: &World, owner: EntityId, avif: Option<u32>) -> f32 {
    // An actor value with no AVIF in this load order contributes nothing.
    let Some(avif) = avif else { return 0.0 };
    world
        .get::<ActorValues>(owner)
        .map_or(0.0, |values| values.current(avif))
}

fn apply_op(world: &World, owner: EntityId, op: &PerkOp, value: f32) -> f32 {
    match *op {
        PerkOp::Set(x) => x,
        PerkOp::Subtract(x) => value - x,
        PerkOp::Add(x) => value + x,
        PerkOp::Multiply(x) => value * x,
        PerkOp::AddRange { min, max } => {
            // The RNG guard lives for the draw alone.
            let unit = match world.try_resource_mut::<StoryManagerRng>() {
                Some(mut rng) => (rng.next_u64() >> 40) as f32 / (1u64 << 24) as f32,
                None => 0.5,
            };
            value + min + (max - min) * unit
        }
        PerkOp::AddAvMult { avif, mult } => value + av_value(world, owner, avif) * mult,
        PerkOp::SetToAvMult { avif, mult } => av_value(world, owner, avif) * mult,
        PerkOp::MultiplyAvMult { avif, mult } => value * av_value(world, owner, avif) * mult,
        PerkOp::MultiplyOnePlusAvMult { avif, mult } => {
            value * (1.0 + av_value(world, owner, avif) * mult)
        }
        PerkOp::Absolute => value.abs(),
        PerkOp::NegativeAbsolute => -value.abs(),
    }
}

/// #6962 — what composing a perk entry point takes (PERK-SUB-002): the entry
/// table, the owner's perks, the `Add Range` draw, the scratch weapon subject
/// the composer lends a base form to, and the scene-alias candidates its
/// conditions write. Called through `Access::with` by every row that composes
/// entries (combat input, NPC combat AI, combat damage, the VATS scan).
pub fn perk_entry_composition_access(access: byroredux_core::ecs::Access) -> byroredux_core::ecs::Access {
    access
        .reads_resource::<PerkEntryTable>()
        .reads::<Perks>()
        .writes_resource::<StoryManagerRng>()
        .reads_resource::<WeaponSubject>()
        .writes::<crate::SceneAliasCandidate>()
}

/// #6962 — what reporting an applied entry's fragment takes (PERK-HOOK-008): an
/// applied FO4 entry with a bound fragment reports its run
/// (`PendingPerkEntries`), looking the owner's reference id up first. Called
/// through `Access::with` by every row whose composed entries can carry one.
pub fn perk_fragment_report_access(access: byroredux_core::ecs::Access) -> byroredux_core::ecs::Access {
    access
        .reads_resource::<crate::PerkFragments>()
        .writes_resource::<crate::PendingPerkEntries>()
        .reads_resource::<crate::papyrus_demo::PapyrusPlayerEntity>()
        .reads::<byroredux_core::ecs::components::FormIdComponent>()
        .reads_resource::<byroredux_core::form_id::FormIdPool>()
}

mod activate;
mod bodies;
mod catalog;
mod gates;
pub use catalog::{hook, hooks, Hook, HookState, UNCLASSIFIED};
pub use gates::{plan_take_perk, plan_take_perk_with_skill_increases, PerkRefusal, PerkTake};
pub use activate::{compose_activate_choices, run_activate_choice, ActivateChoiceOffer, ActivateChoiceRun, PerkActivateChoice};
pub use bodies::{perk_body_system, reconcile_perk_bodies, PerkBodyState};

#[cfg(test)]
mod tests;
