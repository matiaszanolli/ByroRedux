# VATS and Action Points — Product Requirements

**Status**: ACTIVE (2026-12-30). Revision 14 folds in review round 6; revision 15
records VATS-AP-005 built over the FO3 / FNV critical-hit roll (#8139). The
history of every revision is in §12.
Statements about how the original engines
behave cite external sources (the GECK and Fallout 4 CK wiki dumps under
`/mnt/data/src/reference/`, the Fallout wiki, the games' own master files
read with a stated recipe); a claim that could not be verified is marked
**Phase 0: verify** instead of being stated as fact.

**Tracking**: #6350 (parent). Phases: #6644 (0), #6645 (1), #6646 (2),
#6647 (3), #6648 (4), #6649 (5), #6650 (6).

**Scope**: The Vault-Tec Assisted Targeting System as the player meets it in
Fallout 3, Fallout: New Vegas and Fallout 4: entering the mode, pricing every
body part of every valid target, queueing attacks against the Action Points
pool, executing them in a playback with its camera, and the limb damage those
attacks do. The promise is to the player of those three titles and to the
mods that re-tune VATS through game settings, body-part data and weapon
records. Outside it: the menu framework itself (the
[Game UI Integration PRD](../prd/game-ui-integration.md), M48), the perk
entry-point evaluator (the [Perk Entry Points PRD](../prd/perk-entry-points.md),
M24.2),
Fallout 76's real-time VATS, Skyrim's kill cameras, and gore rendering.

**Related**: this document states the *promise*; the designs below own the
*how*. Every mechanism promised here has an owner in this table, or Phase 0
writes the missing design.

| Mechanism | Owning design |
|---|---|
| VATS tuning (`fVATS*` / `fActionPoints*`), AP regen, sourcing | [CHARAL FNV/FO3 ruleset § VATS tuning](../engine/charal-fnv-fo3-ruleset.md#vats-tuning-action-points-regen-and-the-radiation-gauge--built-6350) |
| AP pool and its regeneration lane | [CHARAL §4.7](../engine/charal.md#47-poolregenaccumulator--new-built-pool-regeneration-the-layers-only-fixed-step-system) |
| FO4 Action Points and regen | [CHARAL FO4 ruleset § Action Points](../engine/charal-fo4-ruleset.md#action-points--locked) |
| VATS runtime: mode machine, scan, queue, per-part hit routing through the combat funnel, limb damage and crippled-limb effects, body-part highlight, playback, camera | [VATS runtime](../engine/vats.md), which also names the renderer owner of the highlight |
| Saved VATS state (die-roll state, dismemberment record) and its `FORMAT_MAJOR` bumps | [Save/Load Round-Trip § 2](../engine/save-load-roundtrip.md#2-ecs-snapshot-capture) |
| VATS menu on MenuXml (FO3/FNV) and Scaleform (FO4) | The VATS menu driver (feed, input delegation, part marker): [VATS runtime § Ownership and frame flow](../engine/vats.md#ownership-and-frame-flow); the hosts it runs on: [UI System § MenuXml](../engine/ui.md#menuxml-legacy-ui-m484-oblivion--m485-fo3), [UI System § Scaleform HUD](../engine/ui.md#scaleform-hud-m486-skyrim--m487-fallout-4) |
| Schedule placement of `vats_mode_system` | [Game Loop § schedule](../engine/game-loop.md#the-system-schedule-m27-declared-access) |
| `Control::Vats` input-enable domain | [Scripting § Input enable layers](../engine/scripting.md#input-enable-layers-m472) |
| `vats.*` console commands | [Debug CLI](../engine/debug-cli.md) |
| Menu registry, stack, input routing, MenuXml menus beyond the HUD | [Game UI Integration PRD](../prd/game-ui-integration.md) (`GUI-REG`, `GUI-XML`) |
| Perk entry-point hooks the VATS values compose through | [Perk Entry Points PRD](../prd/perk-entry-points.md) (`PERK-HOOK`) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119
meanings, as in the related designs. Requirement IDs use the `VATS-` prefix.

---

## 1. Product thesis

VATS is the Fallout games' signature combat mechanic: the player stops the
fight, reads a hit chance off every limb of every enemy, spends Action Points
on a queue of shots, and watches them play out. Fallout 3's design paused
real-time combat for it ("While using V.A.T.S., the otherwise real-time
combat is paused", Fallout wiki,
[*Fallout 3 V.A.T.S.*](https://fallout.wiki/wiki/Fallout_3_V.A.T.S.));
Fallout 4 slows global time instead (Fallout 4 CK wiki, *OnTimer -
ScriptObject*: "if global time is slowed because the player is in VATS
selection"). A Fallout title without it is not that title.

ByroRedux has built the data half and the loop's skeleton (§3): every number
comes from the load order's game settings with the vanilla value as the
fallback, and the targeting loop runs from the debug console. What is missing
is everything the player actually perceives (the menu, the playback, limbs
that cripple) and the one test that proves the hit chances are the game's
rather than a plausible reconstruction (#6644).

The corollary that shapes everything below: **every VATS number is load-order
data or captured ground truth, never an engine constant**, and every per-game
difference lives in the game's CHARAL profile row (`CharacterRulesProfile::vats()`),
never in a branch inside the scan, the playback or the menu. A reader can
therefore say what the engine will not do: it will not call the to-hit chain
done (VATS-G-001) on a formula no capture has checked (the chain the scan
uses today is a marked reconstruction), it will not hard-code a camera, and
it will not test `GameKind` inside a VATS system.

---

## 2. Terminology

| Term | Meaning |
|---|---|
| **VATS** | The targeting mode as a whole. Its engine states are the five `GetVATSMode` values (§3.1). |
| **AP** | Action Points: the player's `ActionPoints` actor value, the currency of a VATS queue. Only the player carries it on FO3/FNV at HEAD, a scope the [CHARAL FNV/FO3 ruleset](../engine/charal-fnv-fo3-ruleset.md#vats-tuning-action-points-regen-and-the-radiation-gauge--built-6350) marks as corroborated rather than sourced; nothing here depends on that scope (VATS-NG-006). |
| **`VatsModel`** | The per-game tuning model (`crates/core/src/character/vats.rs`): one field per `fVATS*` / `iVATS*` / `fActionPoints*` setting, load-order GMST over a compiled-in default. Data. |
| **`VatsState`** | The transient runtime resource (`byroredux/src/components/vats.rs`): mode, scan result, queue, AP reservation, die-roll state. State. |
| **Profile row** | `CharacterRulesProfile::vats()`: the game's `VatsModel` defaults, `None` where VATS is not sourced and wired. The only place a per-game VATS difference may live. |
| **Limb table** | A `BPTD` record: the body parts of one skeleton. FO3/FNV humanoids use `DefaultBodyPartData` (GECK wiki *GetHitLocation*: the human body parts are "defined in the *DefaultBodyPartData* BodyPartData object"); FO3/FNV creatures name theirs in `CREA.PNAM` (xEdit `wbDefinitionsFNV.pas:4402`); FO4 actors take it from their race, `RACE.GNAM` (xEdit `wbDefinitionsFO4.pas:11224`; FO4 CK wiki *OnCripple - Actor*: "Each Race form has a BodyPartData property"). Where the table is found is a translate-step difference (VATS-FO4-007). |
| **Body part** | One `BPTD` entry (`BptdPart`): name, target bone, damage multiplier, health percent, limb-condition actor value, to-hit chance, flags. |
| **Limb condition** | The actor value a body part names (`PerceptionCondition` … `BrainCondition` on FO3/FNV). The limb is **crippled** when it reaches zero. |
| **Scan** | `vats_scan`: price every body part of every valid target with the equipped weapon. |
| **Queue / reservation** | The confirmed-pending attacks and the AP they will cost; AP is charged at confirm. |
| **Playback** | `GetVATSMode` 4: the queued attacks executing, with the VATS camera. |
| **Camera shot / camera path** | `CAMS` / `CPTH` records: a playback camera, and the conditional list that selects shots (GECK wiki *CameraShot*, *Camera Paths*). |
| **Ground-truth capture** | A hit percentage read off the vanilla game's VATS display for a fixed, written-down scenario, pinned as a test constant. |
| **Concentrated Fire** | The perk that raises the chance of consecutive shots at the same part by `iVATSConcentratedFireBonus` per prior shot (GECK wiki *VATS Settings*). |

---

## 3. Core model

### 3.1 Mode states

The engine's mode vocabulary is the script-facing `GetVATSMode` contract
(GECK wiki *GetVATSMode*: 0 `VATS_MODE_NONE`, 1 `VATS_TARGET_SELECT`, 2
`VATS_MENU_MODE`, 3 `VATS_SCAN_MODE`, 4 `VATS_PLAYBACK`). `VatsMode` in
`byroredux/src/components/vats.rs` carries those numeric values. What each
state does at HEAD is in the design's
[runtime status](../engine/vats.md#runtime-status); states 2 and 3 are never
constructed (VATS-MODE-004).

| Value | State | World time |
|---|---|---|
| 0 | None | 1.0 |
| 1 | Target select | FO3 0.0 (paused, Fallout wiki *Fallout 3 V.A.T.S.*); FNV 0.0 ("allows the player to freeze combat", Fallout wiki [*Fallout: New Vegas V.A.T.S.*](https://fallout.wiki/wiki/Fallout:_New_Vegas_V.A.T.S.)); FO4 slowed (VATS-FO4-002) |
| 2 | Menu mode | **Phase 0: verify** what the original engine means by it |
| 3 | Scan mode | **Phase 0: verify** what the original engine means by it |
| 4 | Playback | Camera-shot multipliers (VATS-PLAY-005) |

Each state is reported to the user by `vats.status` (`mode=none`,
`target-select`, `menu`, `scan`, `playback`) and, once VATS-SCR-001 lands, to
scripts by `GetVATSMode`.

### 3.2 Runtime status

The [VATS runtime status table](../engine/vats.md#runtime-status) tracks
which mechanisms are implemented and which phase owns the remaining work.

---

## 4. Goals and non-goals

### 4.1 Goals

- **VATS-G-001 — Hit chances are the game's.** For each in-scope game, every
  captured ground-truth scenario is reproduced within one percentage point.
- **VATS-G-002 — The full loop is playable without the console.** On FNV and
  FO3 the player enters, selects, queues, confirms, watches playback and
  returns, with keyboard input and the vanilla menu, on one live gate each.
- **VATS-G-003 — Limbs cripple.** VATS hits damage the targeted limb's
  condition and a limb at zero reports crippled, on FNV and FO3.
- **VATS-G-004 — No dead tuning.** Every in-scope `VatsModel` field has a
  runtime reader or is listed as out of scope in `docs/engine/vats.md`.
- **VATS-G-005 — FO4 runs its own dialect.** FO4 enters VATS in slow motion
  with its own to-hit and AP rules, from its profile row.

### 4.2 Non-goals

- **VATS-NG-001.** The menu framework (MenuXml evaluation, Scaleform host
  methods, menu-stack policy, input routing) is the
  [Game UI Integration PRD](../prd/game-ui-integration.md)'s (M48; its
  `GUI-REG` registry and `GUI-XML-001`…`003` MenuXml menus). This PRD owns
  what the VATS menu shows and which VATS functions its controls call.
- **VATS-NG-002.** Evaluating perk entry points is the
  [Perk Entry Points PRD](../prd/perk-entry-points.md)'s (M24.2,
  `PERK-HOOK-*`). This PRD owns the VATS values those entry points modify and
  the VATS context they read (§5.7).
- **VATS-NG-003.** Fallout 76's VATS: it is real-time (PC Gamer,
  [*Fallout 76 will have 'real-time' VATS*](https://www.pcgamer.com/fallout-76-will-have-real-time-vats/),
  the headline; the article body was not retrievable on 2026-11-01, so no
  quotation is claimed),
  online-only, and the engine's FO76 support is parse-level
  ([game-compatibility.md](../engine/game-compatibility.md#per-game-support-detail)).
- **VATS-NG-004.** Skyrim's kill cameras. The CK wiki's VATS-area condition
  functions select Skyrim's kill cameras (CK wiki *GetVATSBackAreaFree*: "Used
  to select the best available kill cam at the time of the kill event"), not
  a targeting mode; they belong to a combat-presentation feature, not here.
- **VATS-NG-005.** Gore rendering (meat caps, severed-limb meshes, debris).
  This PRD records *which* limb is gone (VATS-LIMB-008); drawing it is a
  renderer and NIFAL feature.
- **VATS-NG-006.** VATS for NPCs. The mode is the player's: GECK wiki
  *GetVATSMode* "returns the player's current VATS view", and the VATS
  entry points the GECK describes run for the player (GECK wiki *Entry
  Point*: "Run when the player enters VATS", "Run when the player queues a
  shot in VATS"). Whether NPCs carry AP at all is a CHARAL
  scope question this non-goal does not depend on.
- **VATS-NG-007.** Starfield ship-subsystem targeting: a ship-combat
  mechanic, not character VATS (§7.1).
- **VATS-NG-008.** VATS inside a co-op session. The
  [P2P Co-op PRD](p2p-coop.md)'s Q5 recommends that no peer stop or slow the
  shared clock while another is connected, so VATS would be unavailable in a
  session on FO3, FNV and FO4; this PRD anticipates that session gate on
  `vats_entry_refusal` and specifies single-player VATS only.
- **VATS-NG-009.** Camera shot settings the engine decodes (VATS-PLAY-003) and
  does not apply: "Min Time", the image-space modifier and "No Tracer" (GECK
  wiki *CameraShot*), and on Fallout 4 the near-target distance, the two spring
  values and the rotation offset (xEdit `wbDefinitionsFO4.pas:7921-7924`).
  §6 row 16 states the effect.

---

## 5. Requirements by area

### Unmet requirements at HEAD on 2026-12-06 (`9a53efd08`)

Every requirement of this section that is not listed here is met: its
observable holds. What implements each is in the design's
[runtime status](../engine/vats.md#runtime-status). *Built*: the mechanism
exists but the observable is not yet shown. *Half met*: one part of a
requirement with two holds. Paths are under `byroredux/src/` unless they name
a crate.

| ID | State | Proof |
|---|---|---|
| VATS-TOHIT-001 | not met | `to_hit_chance_matches_recorded_in_game_percentages` (`crates/core/src/character/vats.rs`) is `#[ignore]`d and both capture lists are empty (#6644) |
| VATS-TOHIT-003 | not met | The role is unverified; step 1 of `VatsModel::to_hit_chance` still multiplies the player's weapon base (`resolve_weapon`, `systems/vats.rs`) |
| VATS-TOHIT-004 | built | Three rays per part (`PART_FAN_OFFSETS`, `systems/vats.rs`); no partial-cover capture |
| VATS-TOHIT-005 | not met | `melee_max_distance` and `melee_reach_mult` have no reader outside `crates/core` |
| VATS-TOHIT-006 | not met | The VATS chance has no arm term |
| VATS-AP-001 | not met | `resolve_weapon` prices a weapon with no override at `ap.attack_pistol` |
| VATS-AP-002 | not met | The New Vegas row reads the rate per frame (`restore_rate_per_frame`, `crates/core/src/character/vats.rs`); the unit is unmeasured |
| VATS-AP-003 | not met | The queue holds attacks only |
| VATS-AP-005 | built | `critical_hit_chance` (`byroredux/src/combat/critical.rs`) adds `fVATSCriticalChanceBonus` to each V.A.T.S. round's critical chance and `apply_attack` rolls each round; `GetVATSValue Is Critical` reports a critical landed round (#8139) |
| VATS-LIMB-001 | half met | FO3 and FNV seed 100 (`body_condition_base`, read by `derive_resolved_actor_values`); the Fallout 4 row seeds none (Phase 6) |
| VATS-LIMB-004 | not met | No hit lowers a limb condition; the formula is unverified |
| VATS-LIMB-005 | built | `vats.limbs` reports a part crippled at or below 0 (`LimbRow::crippled`); scenario 4's `vats-limbs.sh` does not exist |
| VATS-LIMB-007 | not met | Unverified, and no hit damages a limb (VATS-LIMB-004) |
| VATS-LIMB-008 | built | `DismemberRecord` answers *IsLimbGone* and *GetKillingBlowLimb* (`crates/scripting/src/obscript_more/state.rs`); nothing severs or explodes a part yet |
| VATS-LIMB-010 | built | `LimbEffectModel::gun_spread_arm_penalty` (test `a_crippled_arm_widens_the_gun_spread`) has no consumer: the engine computes no gun spread (`limbs.rs`) |
| VATS-LIMB-012 | built | The same report reads the part healthy above 0; the FO3/FNV threshold is unverified and no test raises a crippled limb |
| VATS-PLAY-007 | not met | Unverified; with no shot the world stays frozen and the player's view is kept (§6 row 13) |
| VATS-PLAY-009 | not met | `playback_delay` has no reader |
| VATS-UI-004 | not met | A screen-space marker only; no shared body-part highlight state (#6648) |
| VATS-UI-005 | not met | Fallout 4 wave (#6650) |
| VATS-UI-006 | not judged | No Fallout 4 menu yet to differ from |
| VATS-MODE-001 | not met | `roll_state` is not saved: `VatsState` is transient |
| VATS-MODE-004 | not met | Unverified; `MenuMode` and `ScanMode` are never constructed |
| VATS-PERK-001 | half met | Concentrated Fire adds its bonus per earlier shot at one limb group (`concentrated_repeat_chance`); the grouping is unverified |
| VATS-PERK-002 | half met | FO3/FNV `GetVATSValue` (408) has a catalog row (`crates/scripting/src/condition/catalog.rs`); FO4's 407 has none (#6650) |
| VATS-PERK-006 | not met | No incoming-limb hook (#6649) |
| VATS-SCR-001 | not met | No catalog row for `GetVATSMode` (224); `VatsMode::as_u32` has no production reader (only a test reads it) |
| VATS-SCR-002 | not met | Fallout 4 wave (#6650) |
| VATS-SCR-003 | not met | *SetVATSTarget* declines: it is on the list of `Set…` commands nothing reads (`crates/scripting/src/obscript_more.rs`) |
| VATS-FO4-001 | not met | `CharacterRulesProfile::FALLOUT4` has `vats: None` |
| VATS-FO4-002 | not met | Fallout 4 wave (#6650) |
| VATS-FO4-003 | not met | Fallout 4 wave (#6650) |
| VATS-FO4-004 | not met | No Fallout 4 regen lane |
| VATS-FO4-005 | half met | The AP cost is decoded; the to-hit input is unverified and `vats_base_to_hit` stays 0.0 on FO4 |
| VATS-FO4-006 | not met | Waits on a critical-hit system (Q2) |
| VATS-FO4-007 | half met | The plugin reader decodes `RACE.GNAM` and the part's limb-condition `AVIF`; the runtime does not yet look the table up (#6650) |

### 5.1 To-hit chain (`VATS-TOHIT`)

- **VATS-TOHIT-001.** `VatsModel::to_hit_chance` MUST reproduce every FNV and
  FO3 ground-truth scenario recorded in Phase 0 within ±1 percentage point, in
  `to_hit_chance_matches_recorded_in_game_percentages` with its `#[ignore]`
  removed.
- **VATS-TOHIT-002.** Each ground-truth row MUST be evaluated with the model
  of the game it was captured on (`VatsModel::FALLOUT_NV` for an FNV capture).
- **VATS-TOHIT-003.** The weapon record's Base VATS To-Hit Chance MUST enter
  the chain in the role Phase 0 establishes. At HEAD on 2026-12-04,
  step 1 of `VatsModel::to_hit_chance` computes `weapon_base_to_hit ×
  hit_chance_mult × part_to_hit / 100` (`crates/core/src/character/vats.rs`),
  and `vats_scan` feeds it the base chance of the *player's*
  `EquippedWeapon` (`resolve_weapon`, `byroredux/src/systems/vats.rs`). With the FNV 10mm's 15
  (`FalloutNV.esm`, `WEAP` `Weap10mmPistol` `0000434F`, `DNAM` offset 40, a
  `u8` xEdit names "Base VATS To-Hit Chance" in `wbDefinitionsFNV.pas`;
  re-read 2026-12-04)
  and the shared `skill_factor` 1.0, that chain cannot show more than
  15 × 1.5 = 22.5 % for that pistol on any part whose to-hit chance is at
  most 100, at skill 100, range 0 and full visibility. The sources pull
  both ways. Reading A (the target's held weapon): the GECK wiki *Weapons*
  page calls the field "the chance to hit the weapon when it's held by
  another actor" and says it "is set based upon the size of the weapon", and
  *HighlightBodyPart* lists the weapon as body location 14. Reading B (the
  shooter's weapon): the same *Weapons* sentence says the value "is factored
  before distance, gun skill, and screen percentage", and *VATS Settings*
  says `fVATSHitChanceMult` "multiplies the accuracy of a weapon". **Phase 0:
  verify** which reading the game uses: at equal range, capture the chance
  shown on a body part with two weapons whose base values differ (10mm 15,
  minigun 45), and the chance shown on a target's held weapon for two held
  weapons with different base values. The reading whose prediction matches
  is the role.
- **VATS-TOHIT-004.** The screen-percentage term SHOULD be the part's
  projected, unoccluded share as `fVATSScreenPercentFactor` scales it ("the
  effect of limb screen percentage can be reduced or eliminated", GECK wiki
  *FVATSScreenPercentFactor*). The acceptance is a
  Phase 0 capture with a part half behind cover.
- **VATS-TOHIT-005.** A melee weapon MUST make a target valid only within
  its reach × `fVATSMeleeReachMult`, capped at `fVATSMeleeMaxDistance` (GECK
  wiki *VATS Settings*: "For weapons flagged as Melee, with great range, if
  fVATSMeleeReachMult would set it above fVATSMeleeMaxDistance, it uses
  fVatsMeleeMaxDistance instead"). The page names melee weapons only;
  **Phase 0: verify** whether unarmed (hand-to-hand) attacks follow the same
  rule, by reading the farthest distance at which vanilla FNV offers an
  unarmed VATS attack.
- **VATS-TOHIT-006.** A crippled arm on the player SHOULD reduce the shown
  chance ("Weapon accuracy is reduced in V.A.T.S. by a crippled arm", Fallout
  wiki *Fallout 3 V.A.T.S.*). **Phase 0: verify** the magnitude by capture.
- **VATS-TOHIT-007.** Body parts that name the same limb-condition actor value
  SHOULD be offered as one VATS entry (GECK wiki *Body Part*: "Body Parts are
  'grouped' in VATS by Actor Value").

### 5.2 Action Points (`VATS-AP`)

- **VATS-AP-001.** A weapon that authors no override AP cost MUST be priced at
  the `fActionPoints*` standard of its animation type. A weapon's own AP
  cost is the `DNAM` field xEdit names "Override - Action Points"
  (`wbDefinitionsFNV.pas:8818`), which "Overrides the standard number of
  action points the weapon uses" (GECK wiki *Weapons*).
  **Phase 0: verify** the anim-type → standard mapping by reading the AP shown
  in vanilla FNV for one non-override weapon per animation type.
- **VATS-AP-002.** The FNV AP regeneration rate MUST use the unit Phase 0
  measures, pinned by a test asserting AP per second. The ruleset capture
  says no source states the unit of FalloutNV.esm's `0.06`. **Phase 0: verify** by timing AP refill from empty to full in
  vanilla FNV with a known maximum and comparing to 0.06/s and 3.6/s.
- **VATS-AP-003.** The queue SHOULD accept the non-attack VATS actions the
  engine prices (reload at `fActionPointsReload`; the GECK wiki *GetVATSValue*
  "VATS Action" query names "Attack, Reload, Throw Grenade, etc."),
  observable as a queued reload row in `vats.status` priced at
  `fActionPointsReload`.
- **VATS-AP-004.** While VATS is active, damage the player takes MUST be
  multiplied by `fVATSPlayerDamageMult` ("All damage taken by the player is
  multiplied by this value when VATS is active", GECK wiki *VATS Settings*;
  FalloutNV.esm's own value, in the
  [ruleset capture's re-tune table](../engine/charal-fnv-fo3-ruleset.md#vats-tuning-action-points-regen-and-the-radiation-gauge--built-6350),
  matches "The player character receives only 75% of the normal damage in
  V.A.T.S.", Fallout wiki
  [*Fallout: New Vegas V.A.T.S.*](https://fallout.wiki/wiki/Fallout:_New_Vegas_V.A.T.S.)).
- **VATS-AP-005.** A VATS attack's critical chance MUST include
  `fVATSCriticalChanceBonus` (GECK wiki *VATS Settings*: "Used in the Critical
  Hit Chance Formula") once the combat funnel models critical hits. The FO3 /
  FNV critical-hit roll (`byroredux/src/combat/critical.rs`, #8139) composes
  it for every landed V.A.T.S. round and `GetVATSValue Is Critical` reports
  whether a round was critical.

### 5.3 Limb damage and limb health (`VATS-LIMB`)

- **VATS-LIMB-001.** Every actor whose limb table resolves MUST carry the
  limb-condition actor values its body parts name, at 100. FO3/FNV: GECK
  wiki *Stats List* gives each of the seven condition values (Perception …
  Brain) "Base value is 100"; Fallout 4: FO4 CK wiki *OnCripple - Actor*,
  "The Actor Value is always initialized to 100". The FO4 half lands in
  Phase 6.
- **VATS-LIMB-002.** A VATS hit MUST reach the combat funnel with the body part
  it struck.
- **VATS-LIMB-003.** Health damage from a part hit MUST be multiplied by that
  part's `BPND` damage multiplier (GECK wiki *BodyPartData*: "The damage
  multiplier used for damage done to this body part").
- **VATS-LIMB-004.** A part hit MUST reduce the part's limb condition by the
  amount the Phase 0 formula gives from the hit damage, the weapon's Limb Dmg
  Mult (GECK wiki *Weapons*) and the part's Health Percent ("the percentage of
  the actor's total health at which that body part becomes crippled", GECK wiki
  *BodyPartData*). **Phase 0: verify** the formula: record limb condition
  before and after single hits of known damage on a vanilla NPC.
- **VATS-LIMB-005.** A limb whose condition reaches zero or below MUST report
  crippled in the `vats.limbs <entity>` console command (FO3/FNV: GECK wiki
  *GetVATSValue*, *Cripple Part*: "condition changes from > 0 to <= 0"; FO4:
  FO4 CK wiki *OnCripple - Actor*, "falls to or below 0").
- **VATS-LIMB-006.** A crippled leg SHOULD slow its actor as the load
  order's settings define: one crippled leg multiplies movement speed by
  `fMoveOneCrippledLegSpeedMult`, two by `fMoveTwoCrippledLegsSpeedMult`
  (GECK wiki *Movement Settings*), pinned by a test on the movement speed
  with zero, one and two crippled legs. Crippled arms are VATS-LIMB-010 and -011.
- **VATS-LIMB-007.** Hits outside VATS SHOULD damage limbs through the same
  path (FO4 CK wiki *OnCripple - Actor*: reduced "in normal combat or VATS").
  **Phase 0: verify** the same rule on FO3/FNV.
- **VATS-LIMB-008.** A severed or exploded part SHOULD be recorded per actor
  so `IsLimbGone` and `GetKillingBlowLimb` (GECK wiki, body locations −1…13)
  answer from it.
- **VATS-LIMB-009.** Limb conditions and the dismemberment record MUST
  survive save and load. Limb conditions are `ActorValues` entries, a saved
  component; the dismemberment record of VATS-LIMB-008 is saved state behind
  a `FORMAT_MAJOR` bump (the rule in `crates/save/src/snapshot.rs`), a host
  contract change (README T2) this PRD declares.
- **VATS-LIMB-010.** A crippled arm SHOULD widen gun spread through
  *ArmPenalty* = `fGunSpreadArmBase` + `fGunSpreadArmMult` × *ArmCondition*
  (GECK wiki *Gun Spread Formula*; *ArmCondition* 1 / 0.5 / 0 by arms
  crippled and weapon handedness, as that page defines it), pinned by a
  test on the spread with and without the crippled arm.
- **VATS-LIMB-011.** A crippled arm SHOULD reduce melee damage through
  *MeleeArmConditionPenalty* (GECK wiki *Weapon Damage Formula*), pinned by
  a test on the melee damage with and without the crippled arm.
- **VATS-LIMB-012.** A crippled limb MUST report healthy again in `vats.limbs`
  when its condition rises above zero (FO4: FO4 CK wiki *OnCripple - Actor*,
  "Should the Actor Value later rise above 0, the limb becomes un-crippled";
  FO3/FNV: **Phase 0: verify** that the same threshold applies, by restoring a
  crippled limb with a partial Doctor's Bag or stimpak in vanilla FNV and
  reading `GetAV` on the condition value and the Pip-Boy limb display).

### 5.4 Playback and camera (`VATS-PLAY`)

- **VATS-PLAY-001.** Confirm MUST enter `Playback` (value 4) and execute the
  queue in order, returning to `None` after the last attack.
- **VATS-PLAY-002.** Each attack MUST apply its rolled outcome when that
  attack lands during playback, not at confirm, so the target's health
  changes attack by attack and a rolled miss never damages it. The attack
  animation is
  VATS-PLAY-010.
- **VATS-PLAY-003.** `CAMS` and `CPTH` MUST decode the fields the GECK wiki
  *CameraShot* and *Camera Paths* pages list (model path, location, target,
  action, flags, time multipliers, min/max time, image-space modifier; shot
  list and conditions), at the byte layout xEdit gives
  (`wbDefinitionsFNV.pas:6038-6077` for `CAMS`, `:6079` for `CPTH`; FO3
  `wbDefinitionsFO3.pas:5443`, `:5488`; FO4 `wbDefinitionsFO4.pas:7880`,
  `:7930`).
- **VATS-PLAY-004.** Playback MUST pick the camera path the GECK rule picks:
  "the first, deepest path whose conditions are met" (*Camera Paths*), with
  `GetVATSValue` available to those conditions (VATS-PERK-002), observable
  as the `camera_path=` field `vats.status` prints for each attack during
  playback and pinned by
  `a_fatal_hit_reaches_the_is_fatal_paths_in_the_shipped_trees`, which rolls
  the random gates and requires the picked path to list a shot.
- **VATS-PLAY-005.** During playback the world, player and target time scales
  MUST follow the active shot's Global / Player / Target multipliers (GECK wiki
  *CameraShot*).
- **VATS-PLAY-006.** Playback and the camera MUST advance on `VatsClock` while
  the world is paused, observable as
  `playback_waits_out_a_slot_on_the_vats_clock_not_the_world_dt` passing. The
  menu in a paused world is VATS-UI-008.
- **VATS-PLAY-007.** A shot whose camera path resolves no shot SHOULD fall back
  to the first-person view the *CameraShot* "First Person Camera" option
  describes. **Phase 0: verify** the vanilla fallback.
- **VATS-PLAY-008.** An automatic weapon's VATS attack SHOULD fire for
  `fVATSShotBurstTime` (`fVATSShotLongBurstTime` with Long Bursts set), which
  "determines the number of shots" (GECK wiki *VATS Settings*), pinned by a
  test on the round count of an automatic weapon with and without Long
  Burst. The rounding is the engine's rule (§6 row 9).
- **VATS-PLAY-009.** `fVATSPlaybackDelay` MAY gap consecutive attacks once
  **Phase 0: verify** establishes its meaning (the GECK page gives no
  description).
- **VATS-PLAY-010.** Each queued attack MUST play the player's attack
  animation for the equipped weapon during playback, observable as the
  player's animation state naming that attack while `vats.status` reports
  `mode=playback`.

### 5.5 VATS menu (`VATS-UI`)

- **VATS-UI-001.** On FO3 and FNV the VATS menu MUST be shown on the surface
  the [Game UI Integration PRD](game-ui-integration.md)'s Q1 assigns it;
  under that question's recommendation it is the game's own
  `vats_menu.xml` rendered through the MenuXml route (Q3 below covers only
  the sequencing). The file is in `Fallout - Misc.bsa` of both installs
  (re-read 2026-11-03 with `grep -a -o 'vats_menu\.xml'` over each archive).
- **VATS-UI-002.** For the selected target, the menu's part rows, hit
  percentages, AP costs and queue MUST equal what `vats.status` reports for
  that entity in the same frame; the menu reads `VatsState` and `VatsModel`
  only. The observable: while the menu is open, `vats.status` also prints the
  values the VATS menu driver handed the MenuXml override API
  (`GUI-XML-003`) that frame, one line per row, so the two can be compared
  line for line.
- **VATS-UI-003.** Target cycling, part selection, queue, confirm and cancel
  MUST call `vats_queue_part`, `vats_confirm` and `vats_cancel`, the functions
  the console already calls.
- **VATS-UI-004.** The selected part SHOULD be highlighted on the target
  through one body-part highlight state that `HighlightBodyPart` would also
  set. The GECK wiki *HighlightBodyPart* page says only that "Entering and
  leaving VATS will clear all highlighted body parts" and that one part is
  highlighted at a time; **Phase 0: verify** that vanilla VATS highlights
  the hovered part by capturing target select in vanilla FNV. The design
  names the renderer owner.
- **VATS-UI-005.** On FO4 the menu MUST be shown on the surface Game UI Q1
  assigns it; under that question's recommendation it is
  `Interface\VATSMenu.swf` from `Fallout4 - Interface.ba2` (re-read
  2026-11-03 the same way) through the Scaleform host.
- **VATS-UI-006.** Per-game menu differences MUST be expressed in the menu
  profile the UI layer already keys per game, never as a game test inside the
  VATS systems.
- **VATS-UI-007.** While the VATS menu is open, `ui.menus` (the Game UI
  PRD's `GUI-OPS-001`) MUST NOT report the simulation paused on that menu's
  account, whatever pause flag the per-game menu table gives it under
  `GUI-REG-004` / `GUI-REG-010`: world time during VATS comes from
  `VatsState::world_time_scale` alone, so the menu cannot stop FO4's
  slow-motion world (VATS-FO4-002) or a playback shot's multipliers
  (VATS-PLAY-005), and the two time authorities never compound. Observable
  in scenario 6.
- **VATS-UI-008.** The menu MUST accept queue and cancel while the world is
  paused, observable in scenario 6 while `vats.status` reports
  `world_time_scale=0.00`.

### 5.6 State, rolls and saves (`VATS-MODE`)

- **VATS-MODE-001.** The die-roll state MUST behave as decision Q1 settles
  it, pinned by a test: under Q1's recommendation, `roll_state` round-trips
  through a save and two new games start from different seeds.
- **VATS-MODE-002.** A save request while VATS is active MUST be refused with a
  reported reason, or handled as the vanilla game handles it once **Phase 0:
  verify** records that (attempt a quicksave in vanilla FNV target select and
  playback).
- **VATS-MODE-003.** Cancel, the player's death and a cell change MUST each
  leave VATS with the AP pool unchanged, and a test MUST pin each of the
  three.
- **VATS-MODE-004.** The meanings of `VATS_MENU_MODE` and `VATS_SCAN_MODE`
  MUST be settled (**Phase 0: verify**, by printing `GetVATSMode` from a
  vanilla script while stepping through VATS) before either is constructed.

### 5.7 Perk hooks (`VATS-PERK`)

- **VATS-PERK-001.** The repeat count `PERK-HOOK-003` of the Perk Entry
  Points PRD passes as `concentrated_shot` MUST count queued shots at the
  same VATS entry, where an entry is one limb-condition group
  (VATS-TOHIT-007). `PERK-HOOK-003` owns when the count applies (FO3/FNV
  *Has Concentrated Fire*, code 33 in GECK wiki *GetNthPerkEntryFunction*,
  composed non-zero); this ID owns only what "same part" means. The GECK
  wiki *VATS Settings* example speaks of "a limb", not of a group;
  **Phase 0: verify** by queueing two shots at each of two parts that share
  a condition value (a creature's paired legs) with the perk taken and
  reading the second shot's chance.
- **VATS-PERK-002.** VATS MUST expose its per-action context (weapon, target,
  targeted part, action, distance, success, critical, fatal) for the
  `GetVATSValue` queries the GECK wiki lists (condition function 408 on
  FO3/FNV, 407 on FO4: xEdit `wbDefinitionsFNV.pas:358`,
  `wbDefinitionsFO4.pas:462`), for camera-path conditions and for the
  Calculate To Hit Chance entry point.
- **VATS-PERK-003.** When the Perk Entry Points PRD's Q6 composes the
  "Calculate To Hit Chance" entry point (code 8; GECK wiki *Entry Point*:
  "Run when the player queues a shot in VATS", with "NOTE: Broken as of
  1.1.0035 patch"), its result MUST be the chance `vats.status` shows for
  the queued shot. Whether it composes on FO3 at all is that PRD's Q6, not
  this one's.
- **VATS-PERK-004.** The AP cost `vats.status` shows MUST include the FNV
  "Action Point Cost" entry point (code 40) in the form `PERK-HOOK-005`'s
  verify item settles. "Calculate Weapon Attack AP Cost" (code 3) does not
  price VATS: GECK wiki *Entry Point* runs it "when the player attacks
  outside of VATS", so it is outside this PRD.
- **VATS-PERK-005.** The "Action Point Regen" entry point (code 39) SHOULD
  modify the regen rate the AP lane applies, in the form `PERK-HOOK-005`'s
  verify item settles.
- **VATS-PERK-006.** The "Adjust Limb Damage" entry point (code 6) SHOULD
  modify the limb-condition loss on the *player's* own limbs, the subject
  GECK wiki *Entry Point* gives it ("Run when the player's limbs are damaged
  by something"), through the limb path of VATS-LIMB-004 and VATS-LIMB-007.
  It does not modify the limb damage the player's VATS attacks deal.

All of them compose through the Perk Entry Points PRD's evaluator, which
also owns *Player Kill AP Reward* (`PERK-HOOK-004`); this PRD adds no
perk-specific branch.

### 5.8 Script surface (`VATS-SCR`)

- **VATS-SCR-001.** The `GetVATSMode` condition function (index 224 on
  FO3/FNV and FO4: xEdit `wbDefinitionsFNV.pas:294`,
  `wbDefinitionsFO4.pas:379`) MUST return `VatsMode::as_u32()`.
- **VATS-SCR-002.** FO4's `Game.IsVATSPlaybackActive()` MUST return true
  exactly while the mode is `Playback` (FO4 CK wiki *IsVATSPlaybackActive -
  Game*).
- **VATS-SCR-003.** A destructible reference SHOULD appear in the scan exactly
  when its VATS targeting is on: as the last `SetVATSTarget` set it, or, with
  no such call, as its base object's `DEST` "VATS Targetable" field says (GECK
  wiki *SetVatsTarget*: it "turns VATS targeting on or off for a destructible
  object, overriding the object's base setting"; xEdit
  `wbDefinitionsFNV.pas:2931-2936`, `wbDefinitionsFO3.pas:3080`).

### 5.9 Fallout 4 lane (`VATS-FO4`)

- **VATS-FO4-001.** `CharacterRulesProfile::FALLOUT4` MUST carry a VATS row
  built from Fallout4.esm's own settings.
- **VATS-FO4-002.** FO4 target select MUST publish `fVATSTimeMultTargetSelect`
  as the world time scale instead of 0.0. Fallout4.esm authors 0.04 (re-read
  2026-11-03: the float after `DATA` following the setting's EDID). **Phase 0:
  verify** that this setting is the selection slow-down the FO4 CK wiki
  describes (*OnTimer - ScriptObject*, *Wait - Utility*).
- **VATS-FO4-003.** The FO4 to-hit chance MUST be computed from the
  `fVATSChance*` family Fallout4.esm authors (`fVATSChanceWeaponBaseMultiplier`,
  `…PerceptionMultiplier`, `…DistanceMultiplier`, `…BodyPartMultiplier` and
  siblings), selected by the profile row, with **Phase 0: verify** of their
  composition by FO4 ground-truth captures.
- **VATS-FO4-004.** FO4 AP MUST regenerate at the rate the
  [CHARAL FO4 ruleset § Action Points](../engine/charal-fo4-ruleset.md#action-points--locked)
  owns, built from Fallout4.esm's own settings. The design's rate comes from
  the Fallout wiki *Agility (Fallout 4)* page, while Fallout4.esm authors
  `fActionPointsRestoreRate` = 4.0 (re-read 2026-11-03: the float after
  `DATA` following the setting's EDID). **Phase 0: verify** how the authored
  setting and Agility combine, by timing AP refill from empty in vanilla FO4
  at two Agility values; the design is then corrected if it disagrees.
- **VATS-FO4-005.** FO4 weapon records MUST decode the weapon input the FO4
  chance chain scales. The AP half is settled: FO4 `DNAM` offset 112 is
  xEdit's "Action Point Cost" (`wbDefinitionsFO4.pas:12989`), which the FO4
  weapon decoder reads (`crates/plugin/src/esm/records/items.rs`). xEdit's
  FO4 `DNAM` has no Base VATS To-Hit Chance field (the FO3/FNV `u8` at
  offset 40 has no FO4 counterpart). **Phase 0: verify** which weapon field
  `fVATSChanceWeaponBaseMultiplier` scales (candidates: the "Accuracy Bonus"
  `u8` at offset 105, `wbDefinitionsFO4.pas:12986`, which the decoder reads
  and discards; the Aim Model `WAMD`), by FO4 captures with two weapons
  that differ in one candidate field only.
- **VATS-FO4-006.** If Q2 includes the critical meter, `vats.status` MUST
  report the FO4 critical meter's fill, charged from `fVATSCriticalChargeBase`
  and `fVATSCriticalChargeMult` (Fallout4.esm authors 5.0 and 1.5, re-read
  2026-11-03) in the roles **Phase 0: verify** establishes by FO4 captures of
  the meter before and after one VATS hit. Under Q2's recommendation this ID
  waits with VATS-AP-005.
- **VATS-FO4-007.** On FO4 an actor's limb table MUST resolve from its race's
  `RACE.GNAM` Body Part Data (xEdit `wbDefinitionsFO4.pas:11224`; FO4 CK wiki
  *OnCripple - Actor*: "Each Race form has a BodyPartData property"), with
  FO4's `BPND` decoded at xEdit's layout (`wbDefinitionsFO4.pas:7693-7760`,
  whose limb-condition actor value is an `AVIF` FormID rather than the
  FO3/FNV enum), both in the translate step, so that `vats.status` on FO4
  lists the race's parts instead of the degraded single "Body" part.

---

## 6. Deliberate deviations and risks

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | Die rolls from the game's RNG; reseed behaviour **Phase 0: verify** | Session-deterministic LCG in `VatsState` | — | Identical first rolls every session, so a reload replays or a new session repeats outcomes → VATS-MODE-001, Q1 |
| 2 | Screen percentage of the limb (GECK *FVATSScreenPercentFactor*) | Three-ray occlusion fan | — | Partly covered parts priced high or low → VATS-TOHIT-004 |
| 3 | `fActionPointsRestoreRate` in the game's own unit | FNV value read per frame at 60 Hz | — | FNV regen off by up to 60× → VATS-AP-002 |
| 4 | A vanilla actor's limb table comes from `DefaultBodyPartData` (humanoids, GECK *GetHitLocation*), `CREA.PNAM` (FO3/FNV creatures) or `RACE.GNAM` (FO4) | An actor with no resolvable table gets one "Body" part (`vats_scan`, `byroredux/src/systems/vats.rs`) | — | Modded creatures, and every FO4 actor until VATS-FO4-007, lose limb targeting silently → `vats.limbs` (VATS-LIMB-005) reports actors without a table, and the limb-table resolution metric (§8) counts them |
| 5 | **Phase 0: verify** whether the original keeps VATS mode state in a save, settled by VATS-MODE-002's capture (quicksave in target select and in playback, then load) | `VatsState` transient | — | A save taken mid-VATS restores outside VATS with AP already charged or a queue lost → VATS-MODE-002, VATS-MODE-003 |
| 6 | **Phase 0: verify** that each round of a VATS burst resolves as its own hit, by reading the target's health between the rounds of one automatic attack | Each queued attack lands on its own; an automatic attack's rounds land as one `HitEvent` with `HitShots` and one `PartStrike` per round, and the damage funnel applies Damage Threshold per round and the part multiplier per strike (`damage_threshold_applies_once_per_folded_shot`, `byroredux/src/combat.rs`) | — | An effect that should apply per round beyond those two is applied once: only the first round can be a sneak attack, while since #8139 each round rolls its own critical → VATS-PLAY-008, VATS-AP-005 |
| 7 | FO3/FNV pause, FO4 slow-down | One time-scale axis per profile row | — | None while the scale comes from the row (VATS-FO4-002); a hard-coded scale would be the per-game branch §1 forbids |
| 8 | A severed or exploded limb is drawn gone, with gore (GECK wiki *Weapons*, On Hit: "The weapon will calculate the chance to sever and explode limbs") | Which limb is gone is recorded, not drawn (VATS-NG-005) | — | An actor scripts report as limb-gone still shows the limb → VATS-LIMB-008 keeps the record so a later gore feature reads it |
| 9 | An automatic weapon's burst length is `fVATSShotBurstTime` or `fVATSShotLongBurstTime`, which "determines the number of shots" (GECK wiki *VATS Settings*); the page states no rounding | Rounds = seconds × "Attack Shots/Sec", rounded down, at least one; one AP charge per queued attack (owner decision, 2026-12-04; [design](../engine/vats.md#ownership-and-frame-flow), *Automatic bursts*) | — | A round count unlike the original's → VATS-PLAY-008; a capture of round counts settles it |
| 10 | No source consulted states whether a VATS attack spends ammunition | No ammunition is spent in VATS (the same design paragraph) | — | VATS fire never empties a weapon, so VATS costs less than in the original if the original spends it → VATS-PLAY-008; a capture of the ammunition count before and after a queue settles it |
| 11 | No source consulted states what happens to an attack queued on a target that died earlier in the playback | The attack is dropped at its turn: no roll, animation, camera or playback time, and its AP is given back (#7727; design, *Path selection*) | — | AP returned that the original may keep → VATS-PLAY-001; scenario 5 reads only the charge at confirm |
| 12 | The first, deepest camera path whose conditions are met plays (GECK wiki *Camera Paths*); the page does not order sibling chains or say what a path that only groups does | A grouping path with no shot is passed over when no child matches; the chain with the lowest head form id is walked first (#7725; design, *Path selection*) | — | A shot the original plays is never picked, or another is → VATS-PLAY-004 |
| 13 | With no shot resolved, the *CameraShot* "First Person Camera" option suggests a first-person view (VATS-PLAY-007, unverified) | The world stays frozen and the player's view is kept (design, [runtime status](../engine/vats.md#runtime-status)) | — | Playback looks unlike the original until the fallback is captured → VATS-PLAY-007 |
| 14 | No source consulted defines a camera path's `GetDistance` with no reference | The distance to the VATS target (#7725; design, *Path selection*) | — | A distance-gated path is picked or passed over unlike the original → VATS-PLAY-004 |
| 15 | `GetVATS*AreaFree` reads how far the camera can move out from a side of the target (CK wiki *GetVATSFrontAreaFree*); no source consulted describes `GetVATS*TargetVisible` (525–528) | One level ray from the target's centre along each side: the area check stops at fixed geometry, the visibility check at anything but the target's and the player's bodies (#7725; design, *Path selection*) | — | A single ray misses what is above or below it, so a camera the original rejects can be picked → VATS-PLAY-004 |
| 16 | A shot's "Min Time", image-space modifier and "No Tracer" shape playback (GECK wiki *CameraShot*); Fallout 4 shots add a near-target distance, two springs and a rotation offset (xEdit `wbDefinitionsFO4.pas:7921-7924`) | Decoded and not applied | — | A shot can be shorter than its minimum and plays without its screen effect → VATS-NG-009 |
| 17 | **Phase 0: verify** whether the original keeps a playback camera out of walls and turns the player to face the target, by capturing an attack beside a wall and one on a target behind the player | Neither (design, *Authored camera*) | — | A shot can stand inside a wall, and the attack animation can face away from the target → VATS-PLAY-004, VATS-PLAY-010 |
| 18 | **Phase 0: verify** at what point of the attack animation the original applies the hit, by capturing one VATS shot frame by frame | The attack lands as its slot opens, not at the clip's impact key (design) | — | The target reacts before the shot is seen → VATS-PLAY-002 |

---

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

Waves follow the engine tiers in
[game-compatibility.md](../engine/game-compatibility.md#per-game-support-detail).

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | n/a | No VATS: TES IV has no such mode; the Oblivion CS wiki dump has no VATS page or function (`grep -ril vats cs-uesp-wiki` finds none), and the profile row is `vats: None` |
| Fallout 3 | yes | Wave 1. Same engine dialect as FNV with its own GMST values (`VatsModel::FALLOUT3`); paused target select (Fallout wiki *Fallout 3 V.A.T.S.*) |
| Fallout: New Vegas | yes | Wave 1, reference title and live gate (`vats-targeting.sh`) |
| Skyrim (LE / SE / AE) | n/a | No player VATS: the CK wiki *Weapons* page says "Base VATS To-Hit Chance: Not applicable"; the VATS-area functions there select kill cameras (VATS-NG-004) |
| Fallout 4 | yes | Wave 2: slow-motion target select, its own `fVATSChance*` chain, AP regen, its race-linked limb tables, `VATSMenu.swf` (§5.9), and the game-agnostic limb and playback requirements re-run on FO4 data (Q2) |
| Fallout 76 | out | Real-time VATS in an online-only game, parse-level engine support (VATS-NG-003) |
| Starfield | n/a | No character VATS; its ship-subsystem targeting is a separate mechanic (VATS-NG-007). Evidence today: `Starfield - Interface.ba2` names no VATS `.swf` or `.gfx` movie (`grep -a -o -i -E 'vats[a-z_]*\.(swf\|gfx)'`, re-read 2026-11-03). The GMST list does not settle it: Starfield.esm still carries 45 distinct `fVATS*` names, the FO4 `fVATSChance*` family among them (`grep -a -o -E 'fVATS[A-Za-z0-9_]+' Starfield.esm \| sort -u \| wc -l`, the same day). Bethesda's own guide settles it: enemy body parts cannot be targeted individually, and Targeting Control Systems selects ship systems ([Bethesda Support, *How do I target things in Starfield?*](https://help.bethesda.net/app/answers/detail/a_id/61115/~/how-do-i-target-things-in-starfield%3F)) |

### 7.2 Acceptance

A scenario passes when its observable holds on vanilla data from the user's
own install (`BYROREDUX_FNV_DATA` and siblings); no game file is checked in.

| # | Scenario | Data | Pass rule |
|---|---|---|---|
| 1 | `cargo test -p byroredux-core --features inspect to_hit_chance_matches_recorded_in_game_percentages` | none (constants captured in Phase 0) | Test runs (not ignored) and passes; FNV and FO3 rows present |
| 2 | `docs/smoke-tests/vats-targeting.sh` | FNV | Passes unchanged |
| 3 | `docs/smoke-tests/vats-targeting.sh fo3` | FO3 (`BYROREDUX_FO3_DATA`) | Passes |
| 4 | New script `vats-limbs.sh`: `vats.enter`, three `vats.queue Head`, `vats.confirm`, then `vats.limbs <entity>`; then `input.press quicksave` / `input.press quickload` (the `p5-f5-f9-quicksave.sh` route) and `vats.limbs <entity>` again | FNV, FO3; FO4 in Phase 6 under Q2 | Head condition below its pre-shot value after landed shots; `crippled` reported once it reaches 0; the value is unchanged after the quickload |
| 5 | `docs/smoke-tests/vats-playback.sh`: `vats.confirm` then `vats.status` polled | FNV | `mode=playback` observed with the active shot's time scale, then `mode=none`; the player's `ActionPoints` (read from `ActorValues` through byro-dbg's component query) drops once, by the reservation |
| 6 | `docs/smoke-tests/vats-menu.sh`: `ui.open` the VATS menu (`GUI-OPS-005`), queue a part by key, `vats.status`, `ui.menus`, `ui.close … cancel`; then open it with its action key, queue and confirm by key | FNV, FO3 | The override lines `vats.status` prints for the open menu (VATS-UI-002) equal its part rows for the selected target in the same frame; `ui.menus` reports no pause on the VATS menu's account (VATS-UI-007); after `cancel`, `vats.status` reports `mode=none` and the player's `ActionPoints` is unchanged; queue and cancel work at `world_time_scale=0.00` (VATS-UI-008); the keyboard route returns to `mode=none` with AP charged (VATS-G-002) |
| 7 | New script `vats-fo4.sh`: `--game fo4` in Dugout Inn (`DmndDugoutInn01`, CELL `00001E5D`) targeting Vadim Bobrov (ACHR `00002EFD`), the fixture of the design's [capture table](../engine/vats.md#vanilla-captures), `vats.enter`, `vats.status` | FO4 (`BYROREDUX_FO4_DATA`) | `world_time_scale=0.04` (or the Phase 0 value); the NPC's race parts are listed (VATS-FO4-007), not one "Body" part; FO4 ground-truth rows pass in scenario 1 |
| 8 | `cargo test -p byroredux --bin byroredux vats` (the existing scan and confirm tests plus the new cancel/death/cell-change exit tests of VATS-MODE-003 and the die-roll test of VATS-MODE-001) | none | All pass |

---

## 8. Metrics

The #6350 row of
[ROADMAP Tier 7](../../ROADMAP.md#tier-7--deep-gameplay-systems) will hold the
numbers, and [docs/smoke-tests/README.md](../smoke-tests/README.md) the live
gates. At HEAD on 2026-12-06 that row holds none of them.

| Metric | Definition | Granularity |
|---|---|---|
| Ground-truth agreement | captured scenarios reproduced within ±1 pp ÷ captured scenarios | per game |
| Tuning coverage | in-scope `VatsModel` fields with a runtime reader ÷ in-scope fields | per profile row |
| Limb-table resolution | scanned actors with a resolved `BPTD` ÷ scanned actors | per game, per smoke cell |
| VATS gate pass rate | VATS smoke scripts passing ÷ VATS smoke scripts applicable | per game, per phase |

---

## 9. Delivery sequence

Phases are ordered by what they unblock: correct numbers first, then the
damage they cause, then what the player sees. Each phase's state is its
tracking issue's (the **Tracking** line); this section states the plan and
the exits. Depends on M42 and CHARAL
(as the ROADMAP row says), plus the two sibling PRDs named per phase.

**Phase 0 — Design, captures and verify list (no engine code).** Write
`docs/engine/vats.md`, the runtime design that owns the mode machine, scan,
queue, limb damage, playback and camera, with its own status table replacing
§3.2. Record the ground-truth scenarios in vanilla FNV and FO3 (distance,
part, skill, partial cover, crippled arm, held weapon) and, for Phase 6, FO4.
Close every **Phase 0: verify** item: the base-chance role (VATS-TOHIT-003),
partial-cover and crippled-arm captures (VATS-TOHIT-004/006), the unarmed
reach rule (VATS-TOHIT-005), the anim-type AP mapping and the FNV regen unit
(VATS-AP-001/002), the limb damage formula, the FO3/FNV un-cripple threshold
and the non-VATS rule (VATS-LIMB-004/007/012), the Concentrated Fire grouping
and the hover highlight (VATS-PERK-001, VATS-UI-004), the playback
fallback and delay (VATS-PLAY-007/009), save-in-VATS and the two unnamed modes
(VATS-MODE-002/004), the FO4 time scale, chance chain, AP regen, weapon
input and critical-meter roles (VATS-FO4-002…006), the per-round hit, the
playback camera's walls and facing and the hit's point in the animation (§6
rows 6, 17 and 18), and Starfield's
disposition (settled in §7.1). Resolve §10. Exit:
`docs/engine/vats.md` is checked in with a capture table for FNV and FO3, and
every verify item is answered there or filed as an issue.

**Phase 1 — Numbers the game agrees with (FO3/FNV).** VATS-TOHIT-001…007,
VATS-AP-001…004, VATS-MODE-001…004, VATS-SCR-001 and -003 (the latter does
not gate the exit). Exit: acceptance scenarios
1, 2, 3 and 8 pass; ground-truth agreement is 100 % for FNV and FO3.

**Phase 2 — Limbs.** VATS-LIMB-002…012 (with the `FORMAT_MAJOR` bump of
VATS-LIMB-009); VATS-LIMB-001 is already met on FO3/FNV and
Phase 2 only reports it through `vats.limbs`. Exit: scenario 4 passes on
FNV and FO3, and the crippled-limb effect tests of VATS-LIMB-006, -010 and
-011 pass.

**Phase 3 — Playback and camera.** VATS-PLAY-001…010, VATS-PERK-002's
`GetVATSValue` queries for camera paths. Exit: scenario 5 passes on FNV;
`a_fatal_hit_reaches_the_is_fatal_paths_in_the_shipped_trees` passes with
`--ignored`; the burst tests of VATS-PLAY-008 pass; and VATS-PLAY-007 and
-009 are answered in the design or filed.

**Phase 4 — The menu.** VATS-UI-001…004 and VATS-UI-006…008 on
the MenuXml route. Depends on the
[Game UI Integration PRD](game-ui-integration.md) (M48): its Phase 1 (the
menu registry `GUI-REG`, including the input-owner rule `GUI-REG-009` and
the pause rule `GUI-REG-010`, and the `ui.open` / `ui.close` driver
`GUI-OPS-005`) and its Phase 3 (MenuXml menu loading, input and engine
values `GUI-XML-001`…`003` for FNV and, through the shared Fallout
`MenuProfile`, FO3). Exit: scenario 6 passes on FNV and FO3.

**Phase 5 — Perk hooks.** VATS-PERK-001 and VATS-PERK-003…006 through the
evaluator of the [Perk Entry Points PRD](../prd/perk-entry-points.md)
(M24.2: the phase that delivers `PERK-HOOK-003` and `PERK-HOOK-005`, its
[Phase 3](perk-entry-points.md#9-delivery-sequence), and its Q6 for code 8). Exit: a
test with vanilla Concentrated Fire's own `PERK` record reproduces the GECK
wiki's 63 → 68 → 73 example, and one test per entry point of VATS-PERK-003
(if Q6 composes it), -004, -005 and -006 passes.

**Phase 6 — Fallout 4.** VATS-FO4-001…005 and -007, VATS-FO4-006 if Q2
includes the meter, VATS-UI-005, VATS-SCR-002, and, under Q2's
recommendation, VATS-LIMB-001…005 and -012 and VATS-PLAY-001…006 and -010 on FO4
data (the FO4 half of VATS-LIMB-001 is a `body_condition_base` on the FO4
profile row). Depends on the CHARAL FO4 ruleset's Action Points row and,
for VATS-UI-005, on the Game UI Integration PRD's Fallout 4 wave (its
[Phase 6](game-ui-integration.md#9-delivery-sequence)). Exit: scenario 7 passes, scenario 4 passes on FO4
when Q2's recommendation holds, and ground-truth agreement is 100 % for FO4.

---

## 10. Decisions required

Each needs the project owner. The recommendation is the first option.

1. **Q1 — Die-roll state across saves.** Recommended: save the VATS die-roll
   state with the game, seeded once per new game from the OS. Consequence:
   reloading a save and queuing the same shots gives the same hits and
   misses (a missed queue cannot be re-rolled by reloading), two new games
   roll differently, a test can pin a seed, and the save format changes (a
   `FORMAT_MAJOR` bump, so older saves stop loading). Alternative A: reseed
   from the OS at every engine start and never save it. Consequence: no
   save-format change, and reloading re-rolls a missed queue. Alternative B:
   keep today's fixed seed. Consequence: no work, but every session and
   every new game repeats the same first rolls. Phase 0's check of what
   vanilla does on reload informs this but does not bind it.
   **Decided** (2026-11-03): the recommendation — the VATS die-roll state
   is saved with the game and seeded once per new game from the OS (a
   `FORMAT_MAJOR` bump).
2. **Q2 — FO4 wave scope.** Recommended: slow-motion target select, the FO4
   chance chain, AP regen, race-linked limb tables, the VATS menu, and the
   limb and playback requirements already written for FO3/FNV re-run on FO4
   data; the critical meter (banked criticals) waits for a combat
   critical-hit system (VATS-AP-005). Consequence: FO4 VATS targets limbs,
   cripples them and plays back with its own cameras, but has no critical
   hits until that system exists, so FO4's VATS critical perks do nothing.
   Alternative A: include the critical meter in Phase 6. Consequence: Phase 6
   also builds a combat critical-hit system that no design owns yet.
   Alternative B: the FO4 wave without limbs and playback (target select,
   chance chain, AP and menu only). Consequence: a smaller Phase 6, but FO4
   attacks execute instantly at confirm and FO4 limbs never cripple.
   **Decided** (2026-11-03): the recommendation — the FO4 wave covers
   slow-motion target select, the FO4 chance chain, AP regen, race-linked
   limb tables, the VATS menu, and the FO3/FNV limb and playback
   requirements on FO4 data; the critical meter waits for a combat
   critical-hit system (VATS-AP-005).
3. **Q3 — Whether Phase 4 waits for M48.** Which surface is the product
   (the game's own document or a native page) is the Game UI Integration
   PRD's Q1, not reopened here; VATS-UI-001 and -005 follow whatever that
   question decides, and name the game's own files only because that is its
   recommendation. This question is only sequencing. Recommended: Phase 4
   waits for the Game UI PRD's Phase 1 (`GUI-REG`, `GUI-OPS-005`) and
   Phase 3 (`GUI-XML-001`…`003`) and ships `vats_menu.xml` through MenuXml,
   consistent with the shipped FO3/FNV HUD route. Consequence: no VATS menu
   until those Game UI phases land; the console drives VATS until then.
   Alternative: a native page first (as the dialogue page shipped).
   Consequence: a playable VATS menu before M48's menu-stack work, but a
   second VATS menu to retire later, and VATS-UI-001 waits for a later
   phase.
   **Decided** (2026-11-03): the recommendation — Phase 4 waits for the
   Game UI PRD's Phases 1 and 3 and ships `vats_menu.xml` through MenuXml;
   the console drives VATS until then.
4. **Q4 — Where Concentrated Fire is checked (withdrawn, rev 2).** Settled
   by the Perk Entry Points PRD's `PERK-HOOK-003`, which routes it through
   the *Has Concentrated Fire* entry point; VATS-PERK-001 now owns only the
   grouping rule. Recommended: nothing to decide here; the owner decides it
   in that PRD's approval round.
   **Decided** (2026-11-03): withdrawn at rev 2; settled by the Perk Entry
   Points PRD's PERK-HOOK-003 (approved 2026-11-03), which routes
   Concentrated Fire through the *Has Concentrated Fire* entry point.
5. **Q5 — Playback camera depth.** Recommended: the authored `CPTH`/`CAMS`
   selection (VATS-PLAY-003/004) in Phase 3. Consequence: Phase 3 decodes
   two record types and evaluates camera-path conditions, and playback uses
   the game's own shots and slow-motion multipliers. Alternative:
   first-person playback only in Phase 3, authored cameras later.
   Consequence: a quicker Phase 3, but VATS-PLAY-005's per-shot time scales
   then have no source and playback looks unlike the game.
   **Decided** (2026-11-03): the recommendation — the authored `CPTH` /
   `CAMS` camera selection (VATS-PLAY-003/004) in Phase 3.

---

## 11. Document map

| Need | Go to |
|---|---|
| VATS settings, sourcing, FNV re-tunes, regen-unit caveat | [charal-fnv-fo3-ruleset.md § VATS tuning](../engine/charal-fnv-fo3-ruleset.md#vats-tuning-action-points-regen-and-the-radiation-gauge--built-6350) |
| Pool regeneration mechanism | [charal.md §4.7](../engine/charal.md#47-poolregenaccumulator--new-built-pool-regeneration-the-layers-only-fixed-step-system) |
| FO4 Action Points formulas | [charal-fo4-ruleset.md § Action Points](../engine/charal-fo4-ruleset.md#action-points--locked) |
| MenuXml and Scaleform menu routes | [ui.md](../engine/ui.md) |
| Per-game engine tiers | [game-compatibility.md](../engine/game-compatibility.md#per-game-support-detail) |
| `vats.*` console commands | [debug-cli.md](../engine/debug-cli.md) |
| VATS runtime design, its runtime status and the engine's own rules | [vats.md](../engine/vats.md) |
| Save snapshot and `FORMAT_MAJOR` rule | [save-load-roundtrip.md § 2](../engine/save-load-roundtrip.md#2-ecs-snapshot-capture) |
| Menu framework the VATS menu runs on | [game-ui-integration.md](game-ui-integration.md) |
| Co-op session gate on VATS | [p2p-coop.md](p2p-coop.md) (its Q5) |
| Perk entry-point hooks | [perk-entry-points.md](../prd/perk-entry-points.md) |
| Live gates index | [docs/smoke-tests/README.md](../smoke-tests/README.md) |
| Live milestone state and published metrics | [ROADMAP.md](../../ROADMAP.md) |

---

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-11-01 | First draft | — |
| 2 | 2026-11-01 | Review round 1 folded in: perk entry-point roles (codes 3, 6, 8) against GECK *Entry Point*; VATS-TOHIT-003 code path, arithmetic cap and both source readings; FO4 AP regen vs `fActionPointsRestoreRate`; VATS-LIMB-001/005 sourced from GECK *Stats List* / *GetVATSValue*; VATS-UI-004 citation; Starfield evidence; HEAD precision (VATS-AP-001, VATS-LIMB-008); Q3 sequencing only, Q4 withdrawn to `PERK-HOOK-003`; Phase 4 depends on Game UI Phases 1 and 3, scenario 6 driven by `GUI-OPS-005`; VATS-NG-008 co-op gate (P2P Co-op Q5) | claude: revise |
| 3 | 2026-11-03 | Review round 2 folded in: HEAD re-measured at `8fb9b21d8` (VATS-LIMB-001 already met on FO3/FNV, §3.2 rows 3/10/14 and new row 15, VATS-MODE-003 exit paths, VATS-UI-004 no highlight state, line references, Starfield `fVATS*` count); VATS-FO4-005 AP layout settled from xEdit and the to-hit input made a verify; new VATS-FO4-007 (race-linked FO4 limb tables); VATS-FO4-006 and VATS-MODE-001 made observable; VATS-LIMB-006 re-sourced to GECK *Movement Settings* and split into new VATS-LIMB-010/011 (*Gun Spread Formula* / *Weapon Damage Formula*); VATS-PLAY-002 split into new VATS-PLAY-010; new VATS-UI-007 (VATS menu does not pause the world, against Game UI `GUI-REG-010`); VATS-LIMB-005 FO3/FNV un-cripple and VATS-TOHIT-005 unarmed reach made verify items; VATS-NG-006 re-based on *GetVATSMode*; FNV pause sourced; VATS-UI-001/005 conditional on Game UI Q1, VATS-UI-002 observable; CAMS/CPTH layout cited to xEdit; GetVATSMode/GetVATSValue indices; §6 row 8 (gore); scenarios name data and AP observable; Phase 5/6 dependencies; Q1/Q2/Q3/Q5 consequences, Q2 limb and playback scope; save design in Related and the map | claude: revise |
| 4 | 2026-11-03 | Owner decisions Q1–Q3 and Q5 recorded, every one the recommendation; withdrawn Q4 closed against PERK-HOOK-003 (Perk Entry Points PRD, approved the same day) | owner: approved |
| 5 | 2026-11-03 | → ACTIVE: parent #6350 and phase issues #6644–#6650 filed; the Phase 0 verify items are acceptance criteria of #6644 | — |
| 6 | 2026-11-05 | §3 row 6: the to-hit skill term reads the player's skill for the weapon's `DNAM` @104 code. It had read `ETYP`, an equip-type enum on FO3/FNV, so every weapon priced at the neutral 50 | claude: revise |
| 7 | 2026-12-04 | Review round 3 folded in: HEAD re-measured at `f558cd6d9` into one dated §5 table (Phases 2–4 work: playback, CAMS/CPTH, mode exits, limb effects, dismemberment record, GetVATSValue 408, limb groups, the FO3/FNV menu, FO4 `RACE.GNAM`), every "Today" sentence removed from the requirements and §3.1; line references replaced by symbols; §6 rows 9–13 for burst rounding, no ammunition in VATS, the dead-target drop with its AP refund (#7727), the camera-selection rules (#7725) and the no-shot view; Starfield cited to Bethesda Support; `docs/engine/vats.md` linked in Related and §11; Phase 3 exit names its tests; VATS-PLAY-004 and -008 observables; phase state left to the tracking issues; the status line cut to the current revision. No requirement changed in meaning | claude: revise |
| 8 | 2026-12-04 | Revision 7's text approved: the dated §5 state table at `f558cd6d9`, §6 rows 9–13 (burst rounding, no ammunition in VATS, the dead-target drop with its AP refund, the camera-selection rules, the no-shot view), the Starfield citation, the design links, the Phase 3 exit's tests and the VATS-PLAY-004 / -008 observables | owner: approved |
| 9 | 2026-12-04 | Review round 4 folded in: §6 row 6 re-measured (each attack lands on its own; an automatic attack's rounds fold, with Damage Threshold and the part multiplier per round); VATS-PLAY-006 half met, with its observables (the `VatsClock` playback test, the menu under scenario 6); VATS-SCR-001 proof "no production reader"; §8 metric home worded as future and the ROADMAP #6350 row noted stale; scenarios 5 and 6 name the existing scripts; §3.2 retitled Runtime status; VATS-TOHIT-003's 10mm value cited to the master file and xEdit, re-read 2026-12-04 | claude: revise |
| 10 | 2026-12-04 | Revision 9's text approved: §6 row 6 re-measured (per-round folding), VATS-PLAY-006 half met with its observables, VATS-SCR-001 proof, the §8 metric home worded as future, scenarios 5 and 6 naming the existing scripts, §3.2 retitled, VATS-TOHIT-003's 10mm value cited to the master file | owner: approved |
| 11 | 2026-12-04 | §6 row 12: `GetVATS*TargetVisible` (525–528) reads one level ray per side of the target, stopped by anything but the target's and the player's bodies (owner's engine rule, #7725); the dated §5 table is unchanged; no requirement changed | — |
| 12 | 2026-12-06 | Review round 5 folded in: the state table keeps only unmet requirements, re-measured at `9a53efd08` (PLAY-004 met since `TargetVisible` landed); new VATS-NG-009 for unapplied camera shot settings; VATS-SCR-003 sourced from GECK *SetVatsTarget* and xEdit `DEST`, covers targeting off and the base setting, and is named in Phase 1; VATS-LIMB-005 split into new VATS-LIMB-012, VATS-PLAY-006 into new VATS-UI-008; VATS-UI-002's second MUST reworded as its observable; AP-001 and Concentrated Fire cited; §6 rows 6 (unsourced premise made a verify item), 12 split into 12, 14 and 15, new rows 16–18; scenarios 3 and 6 match the scripts; the §8 ROADMAP note | claude: revise |
| 13 | 2026-12-06 | Revision 12's text approved: VATS-NG-009, the widened VATS-SCR-003, the new VATS-LIMB-012 and VATS-UI-008, §6 rows 14–18, the three new verify items and the state table of unmet requirements | owner: approved |
| 14 | 2026-12-09 | Review round 6 folded in: §6 row 5's assumed save behaviour made a verify item; scenario 7 names the Dugout Inn fixture from the design's capture table; VATS-AP-003 observable; the VATS-menu Related row points at vats.md's ownership section; sibling-PRD phase references link their delivery sections instead of naming old revisions | claude: revise |
| 15 | 2026-12-30 | #8139: VATS-AP-005 built — the FO3 / FNV critical-hit roll adds `fVATSCriticalChanceBonus` per landed V.A.T.S. round, each round rolls its own critical and `GetVATSValue Is Critical` reports it; recorded in `charal-fnv-fo3-ruleset.md` and `vats.md` | claude: revise |
