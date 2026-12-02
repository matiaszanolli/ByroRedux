# VATS limb captures (#6646)

The capture sheet for the three rows of [vats.md](vats.md#verification-still-required) that
gate the remaining Phase 2 work. Fill it in by hand in vanilla Fallout: New Vegas, then in
Fallout 3. Nothing here is a measurement yet: every **Recorded** column is empty.

| Row | Settles | Built when answered |
|---|---|---|
| VATS-LIMB-004 | How much limb condition a part hit removes: from the hit damage, the weapon's Limb Dmg Mult and the part's Health Percent | the damage-to-condition step in the combat funnel, one test per game |
| VATS-LIMB-005 | The value above which a restored limb stops being crippled on FO3/FNV (the GECK says "> 0 to <= 0" for crippling only) | the un-cripple threshold in `vats.limbs` and the leg/arm effects |
| VATS-LIMB-007 | Whether a hit outside VATS damages limbs by the same rule | whether the non-VATS combat path routes through the same step |

Until these are answered the engine makes no limb-damage claim: `vats.limbs` reports the
documented crippling condition (value at or below zero) and nothing else.

## 0. Rules for every capture

- Launch from the Steam client (the Flatpak install here). Starting `FalloutNV.exe` directly fails
  with error 5:0000065434 because the executable needs the running client.
- Vanilla only: the official masters, no mods, no script extender. FOSE / NVSE functions such as
  `GetWeaponLimbDamageMult` are not available, which is why the weapon constants are prefilled below
  from the master instead.
- A separate test save; no gameplay overrides beyond the console commands named here.
- Record the game build (the Steam build id, `1510068` for the installed FNV), the cell and the target
  reference, and keep the screenshots or log text next to the row they back.
- Read values with `GetActorValue <name>` on the selected target (click it in the console, or
  `<refid>.GetActorValue <name>`). Floats to two decimals.

## 1. Constants already in the masters (cross-check, not a capture)

Read from `FalloutNV.esm` with
`cargo run -p byroredux-plugin --example dump_record_subs -- <FalloutNV.esm> BPTD =DefaultBodyPartData`
and `... WEAP =Weap10mmPistol`. The `BPND` layout is the one decoded in
`crates/plugin/src/esm/records/misc/equipment.rs`. The weapon's Limb Dmg Mult is `DNAM` @116 per xEdit
(`wbDefinitionsFNV.pas`); **the engine does not decode that field yet**, so it cannot feed a formula
until the capture says a formula is wanted.

`DefaultBodyPartData` (`0000001D`, every non-player humanoid):

| Part | Limb AV (code) | Damage mult | Health Percent | Base to-hit |
|---|---|---|---|---|
| Head | PerceptionCondition (25) | 2.0 | 20 | 30 |
| Torso | EnduranceCondition (26) | 1.0 | 60 | 60 |
| Left Arm | LeftAttackCondition (27) | 1.0 | 25 | 45 |
| Right Arm | RightAttackCondition (28) | 1.0 | 25 | 45 |
| Left Leg | LeftMobilityCondition (29) | 1.0 | 25 | 50 |
| Right Leg | RightMobilityCondition (30) | 1.0 | 25 | 50 |

`Weap10mmPistol` (`0000434F`): base damage 22, clip 12, Limb Dmg Mult 1.0.

Confirm in game that the target uses this record (an NPC with no `BodyPartData` of its own) before
trusting the table.

## 2. Setup

1. Cell `GSProspectorSaloonInterior`. Pick one living humanoid NPC that is not a creature, not
   essential and not the player; write its reference id in the header below.
2. Freeze it with `tai` (the Toggle AI console command, which stops every actor; gravity still
   applies) so it holds one position, and `tgm` for the player.
3. Stand a fixed distance away (note it in game units) with a clear line to the part you will shoot.
4. Equip the 10mm pistol. Keep the weapon's condition, the player's Guns skill and the ammo the same
   for every row of a table.
5. Reset between rows: `GetActorValue Health` and the six limb values back to their starting numbers
   with `ForceActorValue <name> <value>` for the target (write down the numbers you forced).

| Header field | Recorded |
|---|---|
| Game build | |
| Target reference id and name | |
| Target `GetBaseActorValue Health` | |
| Player Guns skill, weapon, condition | |
| Distance to target (units) | |

## 3. VATS-LIMB-004: damage to condition, in VATS

One shot per row, queued with VATS (hit chance does not matter; reset on a miss and repeat).

After the shot read the target's `GetHitLocation` (the part the game credits) and every limb value.
The part codes are the GECK's: torso 0, head 1, left arm 3, right arm 5, left leg 7, right leg 10.

| # | Part aimed | Health before | Limb value before | Health after | Limb value after | `GetHitLocation` | Health lost | Limb lost |
|---|---|---|---|---|---|---|---|---|
| 1 | Torso | | | | | | | |
| 2 | Head | | | | | | | |
| 3 | Left Arm | | | | | | | |
| 4 | Right Arm | | | | | | | |
| 5 | Left Leg | | | | | | | |
| 6 | Right Leg | | | | | | | |
| 7 | Left Leg, second target health (`ForceActorValue Health` to a different value) | | | | | | | |
| 8 | Left Leg again, different weapon (note its base damage and Limb Dmg Mult from the GECK) | | | | | | | |

Rows 7 and 8 are what separate the terms: a changed total health isolates the Health Percent term,
a changed weapon the Limb Dmg Mult term. Add rows until two readings differ in exactly one input.

## 4. VATS-LIMB-007: the same hits outside VATS

Repeat rows 1 to 6 of section 3 with ordinary aimed shots (scope in; confirm the part with
`GetHitLocation`). Same distance, weapon and starting values.

| # | Part | Health lost | Limb lost | Same as the VATS row? |
|---|---|---|---|---|
| 1 | Torso | | | |
| 2 | Head | | | |
| 3 | Left Arm | | | |
| 4 | Right Arm | | | |
| 5 | Left Leg | | | |
| 6 | Right Leg | | | |

If the limb value falls differently, write down whether the health damage also differs: that tells
the formula apart from a separate non-VATS rule.

## 5. VATS-LIMB-005: where a restored limb stops being crippled

Cripple one arm and one leg (shoot the part until its value is at or below zero; the Pip-Boy limb
shows crippled). Then raise the value in steps and watch both the actor value and the Pip-Boy.

| Step | Action | `GetActorValue` (limb) | Pip-Boy shows | Crippling effect still applies? |
|---|---|---|---|---|
| 0 | crippled, value as left | | crippled | yes |
| 1 | `RestoreActorValue <limb> 1` | | | |
| 2 | `RestoreActorValue <limb> 1` again | | | |
| 3 | one stimpak (partial heal, no console) | | | |
| 4 | Doctor's Bag, if it only partly restores | | | |

For the leg, also note the walking speed against `fMoveOneCrippledLegSpeedMult` (0.85) at each step,
which shows whether the movement penalty follows the Pip-Boy state or the raw value. For the arm,
note whether the weapon spread or swing damage changes at the same step.

Record the first step where the value is above zero and the limb still reads crippled, if any: that
is the case the PRD marks "verify".

## 6. After the captures

Fallout 3 repeats sections 3 to 5 in `MegatonMoriartysSaloon`, with Small Guns and a 10mm pistol; its
limb table is the one in `Fallout3.esm`'s `DefaultBodyPartData` (dump it the same way before relying
on section 1).

Write what was measured into the Recorded columns above and add the evidence location (screenshot
paths or a log) in a line under each table. The engine work follows from those numbers: do not
write a formula into the code before a table here supports it.
