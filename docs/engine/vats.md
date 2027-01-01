# VATS runtime

[VATS and Action Points PRD](../prd/vats.md) · Parent [#6350](https://github.com/matiaszanolli/ByroRedux/issues/6350) · Phase 0 [#6644](https://github.com/matiaszanolli/ByroRedux/issues/6644)

## Ownership and frame flow

CHARAL selects a VATS profile at load time and overlays the winning GMSTs.
The profile supplies tuning to the binary. The parser and translation layer
resolve weapon costs and limb tables before runtime use. The
[FO3/FNV ruleset](charal-fnv-fo3-ruleset.md#vats-tuning-action-points-regen-and-the-radiation-gauge--built-6350)
records which settings came from the masters and which are fallback defaults.
The [FO4 ruleset](charal-fo4-ruleset.md#action-points--locked) owns its AP pool.

The Early VATS system enters target select after the input bindings have been
refreshed. The runtime publishes the world time scale and gates ordinary
player actions. The stable script values are 0 (none), 1 (target select), 2
(menu mode), 3 (scan mode), and 4 (playback). Target select freezes the FO3/FNV
world. The Fallout 4 profile is responsible for its selection scale. Mode,
target and queue identities are tied to the current world. A cell change,
player death or live load drops that session state. The save design stores
the die sequence separately from the transient targeting state.

The scan gathers living actors in range, resolves their limb tables, and
prices each part from its authored node, weapon and skill data, and cover.
Parts that share a limb-condition value use one row. ByroRedux picks the
part with the highest current chance, with ties in authored order, and
keeps one repeat count for the group. The current cover estimator uses
three rays. Phase 1 owns the projected,
unoccluded share and the remaining reach and pricing rules. An unresolved
limb table falls back to a single Body row. The runtime scan and queue are the
source for both the console and the installed menu.

A queue action reserves AP. Confirm rechecks the pool and spends the
reservation once. Canceling before confirm drops the reservation. Phase 3
moves resolution from immediate execution to the individual landings of a
playback sequence. The runtime owns the queue, rolls, weapon animation
requests, and the per-action context used to evaluate camera conditions.

The combat funnel owns part-strike consequences. VATS supplies the struck
part and its health-damage multiplier. The funnel applies defenses and holds
the limb-condition and dismemberment state used by scripts and saves. It
will also own limb-condition loss after the Phase 0 damage rule is verified.
Movement, ranged spread, and melee damage read crippled conditions through
the shared limb effects model.

The MenuXml host owns the installed FO3/FNV document and input. The existing
screen-space marker follows the selected part's projected anchor.
VATS-UI-004 assigns the shared body-part highlight to the binary's
render-data collection and the renderer's scene/overlay pass. A selected
actor and part identify the geometry to highlight. The VATS menu and
`HighlightBodyPart` will publish through that same state. Fallout 4 uses
its Scaleform menu adapter.

Phase 3 owns playback time and the camera. The plugin reader decodes
`CPTH` paths and `CAMS` shots. The runtime evaluates paths in authored
order and takes the first deepest matching branch. It gives the active
shot's time multipliers to the simulation and advances camera and menu
timing on `VatsClock`. A path with no usable shot takes the first-person
fallback specified by the PRD, subject to the vanilla check below.

**Attack animations (VATS-PLAY-010).** A FO3/FNV weapon names its attack by
its `DNAM` animation type (the clip prefix: `h2h`, `1hm`, `1hp`, `2hr`, …) and
its "Attack Animation" group (the GECK *AnimGroups* index); the clip is
`meshes\characters\_male\<prefix><group>.kf`, or its `_a` variant for melee.
The app loop loads it while a VATS mode is up, and playback holds each attack
until it is resolved. `vats_attack_anim_system` gives the player's body to the
clip for each landed attack and restores it afterwards. The attack's slot is
the clip's length at `animation multiplier × attack multiplier`, counted in the
player's animation time: `VatsClock` times the shot's Global × Player
multipliers, or real time with no shot. A record naming no group (`DEFAULT`,
most melee weapons and unarmed) plays AttackRight. That choice is this
engine's: no source states what the original picks. The attack's hit still
lands as its slot opens, not at the clip's impact key. The body is the
third-person one, hidden in first person. `vats-playback.sh` is the live gate.

**Automatic bursts (VATS-PLAY-008).** A weapon flagged "Is Automatic" fires a
burst for each queued attack: `fVATSShotBurstTime`, or
`fVATSShotLongBurstTime` with "Long Burst" set. The GECK *VATS Settings* page
says these determine the number of shots and states no rule. ByroRedux's rule
(owner decision, 2026-12-04): rounds = seconds × "Attack Shots/Sec", rounded
down, at least one (10mm SMG 3, minigun 35); each round rolls the part's chance
and deals one shot's damage; one AP charge per queued attack. The rounds land
together as the burst starts, and only the first can be a sneak attack. No
ammunition is spent in VATS. A capture of round counts in the original would
settle the rounding.

**Actor time scales (VATS-PLAY-005).** The world runs at the shot's Global
multiplier, and `ActorTimeOverrides` runs the player at Global × Player and the
attacked target at Global × Target on top of it. Animation takes the actor's own
`dt`; every package, chase and flee mover multiplies its stride by
`limbs::locomotion_mult`, which carries the rate; the walk cycle, a behavior
graph's speed and the combat attack cooldown count in the same actor time. A
shot that would stop the player plays the attack in real time so the sequence
ends. The player's movement input is locked throughout VATS. Two things stay on
the world's rate: physics bodies, ragdolls included, and a scripted cart route.

**Camera queries (VATS-PERK-002).** The camera path is picked after the damage
funnel has resolved the landing's hit (`vats_camera_select_system`), so *Is
Fatal* is true when the hit killed. An essential actor sent into bleedout is not
fatal. *Is Critical* is true when the landing's critical roll succeeded (#8139;
`apply_attack` rolls each landed round with the attacker's *Calculate My
Critical Hit Chance* hook 1, the target's *Modify Enemy Critical Hit Chance*
hook 36 and `fVATSCriticalChanceBonus`, and sets the context from it). The
critical-effect queries, *Explode*, *Dismember* and *Cripple Part* stay 0
because the engine never does any of them: no hit applies a `CRDT` critical
effect, damages a limb's condition (VATS-LIMB-004) or severs/explodes a part
(VATS-NG-005). *Is Stranger*
answers 0 (the end-of-sequence helper roll below does not set it). *Is Paralyzing
Palm* is true on the strike that rolled Paralyzing Palm
(#8140): an unarmed landed attack with the owner's `Has Paralyzing Palm` hook 29
composed non-zero rolls `fVATSParalyzePalmChance` on the VATS die, then casts the
default `PerkParalyzingPalm` spell (`0x6B20B`, 30 s Paralysis archetype 24) on
the target; the `Paralysis` actor value suspends the target through
`collect_unconscious`.

**V.A.T.S. helpers and Meltdown (#8141).** At sequence end the last living
target at or below `iVATSStrangerMaxHP` can draw the Mysterious Stranger
(hook 28) or Miss Fortune (hook 41), with the shared chance `fVATSStrangerOdds`
composed through *VATS HelperChance* (hook 67); the chosen helper queues its
unique weapon's authored damage against the target and increments its misc stat
(`Mysterious Stranger Visits` / `Miss Fortunate Occurrences`). The helper's
arrival scene and Miss Fortune's status effects are not modelled. A player kill
with an Energy Weapon while holding *Has Meltdown* (hook 46) detonates the
`DOBJ` slot 24 explosion at the victim and queues mine-style blast hits,
chaining on further kills.

**Path selection (VATS-PLAY-004).** The first, deepest `CPTH` whose conditions
hold plays (GECK *Camera Paths*). What the conditions read (#7725):

- `GetVATS{Front,Left,Back,Right}AreaFree` (FO3 / FNV 518-521): how far the
  camera can move out from that side of the target before something solid stops
  it (Creation Kit wiki, *GetVATSFrontAreaFree* and its siblings; the FO3 / FNV
  names are xEdit's). Later games put other functions on these numbers, which
  stay unmodelled there.

This engine's rules, where no source states one; a vanilla capture would settle
each:

- A path that has children and lists no shot only groups them. When none of
  its children matches, it is passed over for its next sibling; a path with no
  children and no shot is still picked, and keeps the player's view. Without
  this, most kills had no camera, because the groups' children ask for
  `TargetVisible`.
- A level can author several sibling chains with no predecessor
  (`FalloutNV.esm`'s top level has three, and three nested levels have two).
  The chain with the lowest head form id is walked first.
- An attack still queued on a target that is already dead is dropped when its
  turn comes (#7727): it rolls no hit and plays no animation or camera, it takes
  no playback time and its AP is given back. Attacks on targets still up play
  on, and the sequence ends after the last one. A target that has left the world
  counts as dead. No source consulted says what the original game does.
- A path's `GetDistance` with no reference (every FO3 / FNV one) is the distance
  to the VATS target.
- The area checks cast one level ray from the target's centre along each side of
  the way it faces, to the first fixed geometry; actors and loose objects do not
  count, and an open side reads 4096.
- `GetVATS{Front,Left,Back,Right}TargetVisible` (FO3 / FNV 525-528) read how far
  out from that side a camera still sees the target. No source consulted
  describes them: the GECK and Creation Kit wiki pages are empty, and the names
  are xEdit's. Every comparison in `FalloutNV.esm` and `Fallout3.esm` is `>` or
  `>=` against a distance (60 to 320 units), so the reading is a distance, like
  the area checks'. It is the same level ray from the target's centre along each
  side, stopped by the first thing of any kind: fixed geometry, other actors and
  loose objects all count, the target's and the player's own bodies do not, and
  an open side reads 4096. A camera that far out on that side has a clear line
  to the target's centre, since that line is the same ray. So the reading never
  exceeds the area check's on the same side, and falls short of it only when an
  actor or a loose object stands in the way.

One `FalloutNV.esm` path uses `GetScriptVariable` (53). The evaluator reads
the local from the referenced object's script when that object is loaded
and the script declares the requested slot.

**Authored camera (VATS-PLAY-003).** Each shot names a camera mesh, the actor
its offset is taken from ("Camera Location"), the actor looked at ("Camera
Target") and flags. A mesh is one node, animated or still, over a `NiCamera`;
the 139 FNV meshes all import (`byroredux_nif::anim::import_camera_path`). The
app loop places the shot after the scheduler (`systems/vats_view.rs`) and only
the renderer draws from it: the camera entity stays at the player's eye, so
gameplay rays and audio do not move. Temporal history is reset on every cut,
and a first-person player's body is drawn while a shot is up.

From the data: the offset and its animation, the lens (the frustum half-width,
animated by `BSFrustumFOVController`), the two actors, "Position Follows",
"Rotation Follows Target", "Don't Follow Bone" (unset: the attacker's `Weapon`
node), "Target % Between Actors" and "First Person Camera".

This engine's rules, where no source states one; a vanilla capture would settle
each:

- The offset is read in a level frame whose forward runs from the attacker to
  the target. The mesh names agree with it (`DefaultShootLeft02` is behind and
  left of the attacker, `SimpleFrontHit02` in front of the target).
- The camera is aimed at its Camera Target when the shot starts, and keeps
  turning to it only with "Rotation Follows Target". The mesh's rotation is not
  read: most animated meshes hold a near-identity one.
- An actor's centre is `Bip01 Pelvis`, else the actor's origin. As posed here
  `Bip01` rests on the ground.
- Every mesh runs from its start on `VatsClock`, "Start At Time Zero" or not.
- The authored horizontal half-width is kept and the height follows the
  viewport.
- A shot placed on or aimed at the projectile keeps the player's view: playback
  fires none.

Not done: camera collision (a shot can stand inside a wall), "Min Time", the
near-target distance, the two spring values, the rotation offset, the shot's
imagespace modifier, "No Tracer", and turning the player to face the target.
The unapplied shot settings are outside the PRD (VATS-NG-009).
Billboards keep facing the player's eye during a shot.

## Runtime status

| Mechanism | Implemented | Remaining |
|---|---|---|
| Tuning and AP | FO3/FNV profiles, merged GMSTs, player AP pool and regen, player damage scaling in the combat funnel, and the critical-hit roll's `fVATSCriticalChanceBonus` per landed round (#8139) | #6645 owns measured regen units, default weapon pricing and reload. |
| Scan and to-hit | BPTD, weapon AP override, equipped weapon skill, aim nodes, limb groups and three-ray cover | #6645 owns the vanilla-pinned chance chain, projected cover and melee. #6403 tracks the empty ground-truth fixture. |
| Mode and queue | Target select, AP reservation, confirm and cancel, death/cell/load exits, save refusal during active VATS | #6645 owns the saved die sequence and script/scan integration. |
| Limb routing | Per-shot `HitParts` metadata, per-part health damage, limb reporting, crippled movement/spread/melee and saved dismemberment record | #6646 owns limb-condition damage and healing parity, VATS and ordinary hit routing, and A4. |
| Playback and camera | Confirm charges the AP and enters `Playback` (value 4); `vats_playback_system` lands the queue one attack per tick, rolling each at its landing, and returns to `None` after the last (VATS-PLAY-001/002). Each attack plays under the first, deepest `CPTH` whose conditions hold against its `GetVATSValue` context (function 408 on FO3/FNV: weapon, target, targeted part, action, distance, success, fatal; the area and visibility checks and a reference-less `GetDistance`, above; VATS-PLAY-004, VATS-PERK-002), and the world time scale follows the active shot's Global multiplier (VATS-PLAY-005). `VatsClock` carries the un-scaled frame time during every mode; playback and the shot timers read it (VATS-PLAY-006). Each attack plays the equipped weapon's attack animation, which sets its slot length (VATS-PLAY-010, above), and the player and the attacked target animate and move at the shot's Player and Target multipliers. The plugin reader decodes FO3/FNV/FO4 CAMS and CPTH. | Each shot's authored camera draws the view (VATS-PLAY-003, above). #6647 still owns camera collision, turning the player, landing at the clip's impact key, and the FO4 `GetVATSValue` (407, #6650). `fVATSPlaybackDelay` stays unread until PLAY-009 verifies its meaning. With no path resolving a shot the world stays frozen and the player's view is kept; the vanilla fallback (PLAY-007) is not yet captured. |
| Menu | FO3/FNV installed MenuXml feed, input delegation, screen-space part marker and A6 gate | #6648 owns the shared rendered and scripted body-part highlight. #6650 owns the FO4 Scaleform leg. |
| Perks | Hook 8 composes scan hit chance. The queue adds Concentrated Fire for repeat shots on one limb group. Hooks 39 and 40 compose the player's AP regen rate and queued attack cost. Hooks 1 and 36 compose each landed round's critical chance with `fVATSCriticalChanceBonus` (#8139), and hook 2 its critical damage. Hooks 28, 41 and 67 compose the end-of-sequence V.A.T.S. helper roll, and hook 46 triggers Meltdown on Energy Weapon kills (#8141); the helper queues its weapon damage and counts its misc stat. | #6649 owns vanilla confirmation of grouped repeats and the incoming-limb hook. The helper NPC's scene and Miss Fortune's status effects remain unmodelled. |
| Fallout 4 | The plugin reader decodes the race's body-part link and the part's limb-condition AVIF. The ruleset describes the AP pool. | #6650 owns runtime limb seeding and lookup, selection scale, chance, regen, Scaleform, and playback parity. VATS-FO4-006 waits on the combat critical-hit system. |

The New Vegas master stores Math Wrath (PERK `00135EC3`) as Multiply
0.9 on hook 40. Its description applies the reduction to VATS AP costs.
Nerves of Steel (PERK `000E2C49`) uses Multiply 1.2 on hook 39 and
describes faster AP recovery. The hooks compose the per-attack cost and
the normalized AP rate. The base New Vegas regen unit still needs a
vanilla timing measurement.

### Tuning readers and ownership

| Fields | Reader or phase |
|---|---|
| `ap.restore_rate`, `ap.restore_rate_per_frame` | AP regen through `ap_regen_per_second`. FNV units are pending a vanilla timer measurement. |
| `ap.attack_pistol` | Current fallback in `resolve_weapon`. |
| `ap.attack_rifle`, `ap.attack_one_hand_melee`, `ap.attack_two_hand_melee`, `ap.attack_unarmed`, `ap.attack_grenade`, `ap.attack_mine`, `ap.attack_launcher`, `ap.attack_handle`, `ap.reload` | Phase 1 weapon defaults and reload pricing. |
| `ap.heal`, `ap.power_attack_mult`, `ap.vats_melee_mult` | Outside the priced action set in this delivery sequence. |
| `hit_chance_mult`, `max_chance`, `distance_factor`, `skill_factor`, `max_engage_distance`, `screen_percent_factor`, `concentrated_fire_bonus` | Scan, to-hit and queue pricing. |
| `melee_max_distance`, `melee_reach_mult` | Phase 1 reach. |
| `player_damage_mult` | Incoming player weapon damage in the combat funnel while VATS is active. |
| `critical_chance_bonus` | FO3/FNV per-round critical chance (#8139); FO4 waits with VATS-FO4-006. |
| `shot_burst_time`, `shot_long_burst_time`, `playback_delay` | Phase 3. The delay reader depends on the vanilla finding. |
| `paralyze_palm_chance` | Unarmed special moves: rolls Paralyzing Palm (#8140). |
| `stranger_odds`, `stranger_max_hp` | End-of-sequence V.A.T.S. helper roll (#8141). |
| `spread_mult`, `stealth_mult`, `automatic_melee_damage_mult`, `damage_to_weapon_mult`, `destructible_mult`, `melee_warp_distance_mult`, `h2h_warp_distance_mult`, `stranger_distance`, `range_spread_max`, `range_spread_uncertainty` | Outside the delivered VATS phases. Scripted destructible eligibility is tracked separately under VATS-SCR-003. |

## Vanilla captures

Use the vanilla executable and official base master, with a separate test save
and no gameplay overrides. Record the game build, cell and target reference,
player and target positions in game units, relevant skill or Agility, both
weapons, targeted part, arm condition, and cover. Capture the displayed
integer percentage before queueing. For Concentrated Fire record the
percentage after each queue action. Keep the evidence location with the row
so a later formula change can be checked against the same capture.

| Game | Fixture | First comparisons | Recorded percentages |
|---|---|---|---|
| Fallout: New Vegas | `GSProspectorSaloonInterior`, an unobstructed living humanoid | 10mm torso at fixed range, two Guns values, alternate weapon, half cover, and crippled shooting arm | Pending |
| Fallout 3 | `MegatonMoriartysSaloon`, an unobstructed living humanoid | 10mm torso at fixed range, two Small Guns values, alternate weapon, half cover, and crippled shooting arm | Pending |
| Fallout 4 | Dugout Inn, `DmndDugoutInn01` (CELL `00001E5D`), Vadim Bobrov (ACHR `00002EFD`, base NPC_ `00002EFC`) | Repeat the distance and cover sweep. Record the equipped weapon's accuracy inputs and AP-refill timings at two Agility values. | Pending |

The Fallout 4 fixture is the A7 target. Its cell and actor placement resolve
in the installed `Fallout4.esm` through `dump_cell_refs`. The acceptance
run requires a living Vadim with separately reported race-linked limb parts
and the selection time scale published by `vats.status`.

### Verification still required

| Requirement | Vanilla observation |
|---|---|
| VATS-TOHIT-003 | At the same range and skill, compare the player's 10mm and minigun. Then keep the player's weapon fixed and swap the target's held weapon. Record the ordinary body part and held-weapon percentages. |
| VATS-TOHIT-004 / 006 | Compare an open part and that same part half behind cover. Repeat with a crippled and a healthy shooting arm. |
| VATS-TOHIT-005 | Record the farthest valid FNV targeting distance with bare hands. |
| VATS-AP-001 / 002 | Use one weapon with no AP override per animation class. Time full refill from empty in FNV at a recorded maximum AP. |
| VATS-LIMB-004 / 005 / 007 | Measure known single-hit damage and pre/post limb condition in and out of VATS. Partially restore a crippled limb and record both the displayed and actor-value condition. The fill-in sheet is [vats-limb-captures.md](vats-limb-captures.md). |
| VATS-PERK-001 | Queue repeat attacks on two body parts sharing a limb condition with Concentrated Fire unlocked. |
| VATS-UI-004 | Capture the visual treatment of a hovered part in FNV. |
| VATS-PLAY-007 / 009 | Record the no-shot camera fallback and compare attack spacing while changing `fVATSPlaybackDelay`. |
| VATS-MODE-001 / 002 / 004 | Repeat the same encounter after load, attempt quicksave during target select and during playback, and log the vanilla script's mode value across transitions. |
| VATS-FO4-002 / 003 / 004 | Measure selection time scale, capture the hit chance sweep and time AP refill at two Agility values. |
| VATS-FO4-005 / 006 | Compare accuracy inputs with controlled weapon records and separately capture the critical meter before and after one VATS hit for the deferred critical system. |

Bethesda's Starfield targeting guide describes on-foot reticle aiming and
explicitly says enemy NPC body parts cannot be individually targeted.
Targeting Control Systems selects ship systems. Starfield has no
character VATS under the PRD's definition.
[Bethesda Support, How do I target things in Starfield?](https://help.bethesda.net/app/answers/detail/a_id/61115/~/how-do-i-target-things-in-starfield%3F)
