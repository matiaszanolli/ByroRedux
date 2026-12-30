# Perk Entry Points — Product Requirements

**Status**: ACTIVE (2026-12-30). Revisions 11 to 15 (PERK-HOOK-013 with its condition 214 follow-ups, then Skyrim's tab subjects and Phase 3's state) are approved by revision 16. Revision 17 (PERK-HOOK-014) is approved by revision 18. Revision 19, which records PERK-HOOK-014's hooks composed and corrects its account of hook 12, is approved by revision 20. Revision 21, which blocks the three companion perception hooks and records Phase 3's exit, is approved by revision 22; revision 23 records hooks 20 and 32 composed, revision 24 records hook 23 composed, revision 25 records the unarmed special moves' hooks composed, revision 26 records hook 11 composed, revision 27 records hooks 48 and 68 composed, revision 28 records hook 57 composed, revision 29 records hooks 28, 41, 46 and 67 composed, revision 30 records hooks 34, 37, 38, 53 and 54 composed, revision 31 records hooks 59 and 72 composed, revision 32 records hooks 1, 36 and 52 composed, and revision 33 records hook 47 composed and awaits the owner's approval of that wording; revision 10 recorded the owner's approval of revision 9, which folds in review round 5; the history is §12. Statements
about how an original engine, format or tool behaves cite external sources
(the Creation Kit and GECK wikis in their local dumps, xEdit's record
definitions); a claim that could not be verified is marked **Phase 0:
verify** instead of being stated as fact.

**Tracking**: #6635 (parent). Phases: #6651 (0, open), #6652 (1, closed 2026-11-07), #6654 (2, closed 2026-11-08), #6657 (3, open), #6659 (4, open).

**Scope**: What the engine promises a `PERK` record does once an actor holds
it, on Fallout 3, Fallout: New Vegas, Skyrim and Fallout 4: every entry body
(Quest, Ability, Entry Point) decoded and acted on, every entry-point *hook* the
masters author either composed by the calculation it modifies or reported with
the reason it is not, and the record's own availability gates honoured when a
perk is taken. It covers the decode residue (record-level conditions, Fallout 4
parameters, rank chains, typed activate data) and the consumer, because a
decode with no reader is the "parsed but unconsumed" anti-pattern ROADMAP
tracks ([Known Issues](../../ROADMAP.md#correctness-and-content)). Out of it:
building the gameplay systems a hook modifies (critical hits, limb damage,
hacking, karma), a level-up menu, Oblivion (no `PERK` record), Fallout 76, and
the Starfield runtime (§10 Q3).

**Related**: this document states the *promise*; the designs below own the
*how*. Every mechanism promised here has an owner in this table, or Phase 0
writes the missing design.

| Mechanism | Owning design |
|---|---|
| `PERK` record decode, `EsmIndex.perks` | [ESM Records](../engine/esm-records.md) |
| Entry-point composition, `PerkEntryTable`, the shipped hooks | [Scripting § Perk entry points](../engine/scripting.md#perk-entry-points-m472) |
| Perk fragments (FO4 `Fragment_Entry_NN` by `EPFB`, Skyrim's fragment layout by `EPF3` index, `perk.run`) | [Scripting § Perk fragments](../engine/scripting.md#perk-fragments-m472) |
| The surface the activate choice appears on (§10 Q5) | [Game UI Integration PRD](game-ui-integration.md) (surface S3) |
| Quest body: starting a quest and setting its stage | [Scripting § Quest stage runtime](../engine/scripting.md#quest-stage-runtime) |
| Ability body: the actor's `SpellList` and constant-spell application (`magic::add_spell`) | No design owns it at HEAD; Phase 0 adds the subsection to [Scripting § Perk entry points](../engine/scripting.md#perk-entry-points-m472) |
| Condition evaluation of `PRKC` tabs | [Scripting § Condition evaluator](../engine/scripting.md#condition-evaluator-m471) |
| `Perks`, the per-game dialect row, perk gates | [CHARAL](../engine/charal.md) |
| VATS hooks (Concentrated Fire, AP) | [CHARAL FO3/FNV ruleset § VATS](../engine/charal-fnv-fo3-ruleset.md#vats-tuning-action-points-regen-and-the-radiation-gauge--built-6350); the VATS values they modify: [VATS PRD](vats.md) (`VATS-PERK`) |
| Recording a hook the original shipped broken (§10 Q6) | [Built-in Fixes](../engine/builtin-fixes.md) |
| Fallout 4 perk chart (ranks, level gates) | [CHARAL FO4 ruleset § Perk chart](../engine/charal-fo4-ruleset.md#perk-chart--complete-7--7-special-columns-70-perks) |
| Crafting perks (`Mod Tempering Health`) | [Story Manager § Producer inventory](../engine/story-manager.md#64-producer-inventory-what-can-fire-today) |

**Sources**: wiki pages are cited by short name and read from the local
dumps under `/mnt/data/src/reference/`: *CK* = `ck-uesp-wiki/(main)/` (Skyrim
Creation Kit), *FO4 CK* = `falloutck-uesp-wiki/(main)/`, *GECK* =
`geck-uesp-wiki/(main)/`, *CS* = `cs-uesp-wiki/(main)/`, *UESP* =
`uesp-wiki/`; "CK *Perk*" is `ck-uesp-wiki/(main)/Perk.wiki`, and "the FO4
CK entry-point template" is `falloutck-uesp-wiki/Template/Perk Entry
Point.wiki`, which the FO4 CK's *Perk Entry Point* page includes. xEdit record
definitions are `Core/wbDefinitions<Game>.pas` on the TES5Edit `dev-4.1.6`
branch (<https://github.com/TES5Edit/TES5Edit/tree/dev-4.1.6/Core>), commit
`d4c0524`, fetched 2026-11-01; the copies read are under `/mnt/data/tmp/`.

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119
meanings, as in the related designs. Requirement IDs use the `PERK-` prefix.

---

## 1. Product thesis

A perk is the player's reward for levelling and most of what makes two
characters of the same level play differently. In every Fallout and in Skyrim
it is data: the Creation Kit says an entry point "allows you to modify a
specific, predefined part of the code" (CK *Perk*), and the GECK
describes each hook by the calculation it runs in ("Run when the player gains
any experience", GECK *Entry Point*). A perk the engine decodes but does not
apply is worse than one it ignores: the player spends a level on it and nothing
happens, with no message. The feature is for players of Fallout 3, New Vegas,
Skyrim and Fallout 4, and for the authors of perk mods, whose work is this same
entry-point data (Ordinator is in the
[conformance corpus](legacy-mod-compatibility.md#72-candidate-corpus)).

The decode half of M24.2 is mostly done at HEAD and the composition runtime
already exists for a handful of hooks (§3). What is left is the long tail, and
the promise that makes the tail tractable is this one:

**Every authored hook has exactly one stated outcome.** For each game, every
entry-point index the masters author is either composed by the calculation it
names, or listed with the reason it is not (no such calculation in the engine,
the original never ran it, a subject the engine cannot supply). No entry is
silently inert. The engine will not invent a calculation to give a hook a home,
and will not fire an entry whose conditions it cannot evaluate.

---

## 2. Terminology

| Term | Meaning |
|---|---|
| **Entry** | One `PRKE`…`PRKF` block of a `PERK` record: a header (type, rank, priority), a body and its condition tabs. `PerkEntry` in `crates/plugin/src/esm/records/misc/magic.rs`. |
| **Body** | The entry's payload, one of `PerkEntryBody::Quest`, `::Ability`, `::EntryPoint`. |
| **Hook** | An entry-point index in one dialect — the hard-coded calculation an `EntryPoint` body modifies. "Calculation hook" in [scripting.md](../engine/scripting.md#perk-entry-points-m472). |
| **Dialect** | The per-game entry-point numbering, `PerkEntryPointDialect` on the CHARAL profile row (`crates/core/src/character/profile.rs`). |
| **Function** | `DATA` byte 1 of an `EntryPoint` body: the math (Set, Add, Multiply, …) or a non-value action (Add Leveled List, Add Activate Choice, Select Spell, Select Text, Set Text). |
| **Value function** | Functions 1–7 and, on Skyrim and later, 12–14: the ones that produce a number from a number. Everything else is a **non-value function**. |
| **Parameter type** | `EPFT`, which selects the `EPFD` shape. Not the function (xEdit `wbDefinitionsTES5.pas`, `PERK`). |
| **Tab** | A `PRKC` condition group. Tab 0 is the perk owner; the others are subjects the calculation supplies (weapon, target, attacker, item, …). |
| **Subject** | The entity a tab's conditions run on. |
| **Composition** | `compose_entry_point`: the owner's held entries on one hook applied to a base value in priority order. |
| **Hook catalog** | The machine-readable table this PRD adds, one row per hook per dialect, carrying the hook's state (§3) and its tab subjects. |
| **Gate** | A condition on *taking* a perk, as opposed to on an entry firing: the record-level conditions, the `DATA` level and playable flag, the next-rank link. |

---

## 3. Core model

### 3.1 Hook states

Every hook in every in-scope dialect has exactly one state. The hook catalog
holds it and `perk.hooks` (PERK-DX-002) prints it.

| State | Meaning | Reported as |
|---|---|---|
| **Consumed** | A calculation in the engine composes the hook. | `consumed: <calculation>` |
| **Pending** | In this PRD's scope; the calculation exists or is built here, the composition call is not yet made. | `pending: <requirement id>` |
| **Blocked** | The calculation the hook modifies does not exist in the engine, and building it belongs to another milestone. | `blocked: <system>, <milestone or issue>` |
| **Inert** | The original engine does not run the hook (the GECK marks it "Not Implemented", the CK *Perk Entry Point* "Not Used"), or xEdit names it reserved or unused. | `inert: <source>` |

### 3.2 Entry fireability

An entry on a Consumed hook is, at a given call site, one of:

| Class | Meaning |
|---|---|
| **Fireable** | Every tab that carries conditions has a supplied subject, and every condition is one the M47.1 evaluator models. |
| **Subject-gated** | A conditioned tab has no subject at this call site (today: the weapon tab of every hook but the weapon-damage and Damage Threshold ones, and any weapon tab on a creature's natural attack). The entry does not fire. |
| **Unmodelled** | A condition function the evaluator does not model (`condition::is_modeled` is false). The entry does not fire. |

Both non-fireable classes are fail-closed today (`tabs_pass` in
`crates/scripting/src/perk_entry_points.rs`) and stay that way; this PRD adds
the reporting (PERK-DX-003) and shrinks the first class (PERK-SUB).

### 3.3 Inventory at HEAD

The inventory below is the state at HEAD on 2026-11-20, re-read in review round 3
against the code cited (R8 re-read on 2026-12-09); the 2026-11-03 version listed items Phases 1 and 2 have
since shipped. It is hand-written and goes stale. The hook rows are not here: the
hook catalog (`crates/scripting/src/perk_entry_points/catalog.rs`, PERK-HOOK-001)
holds them and `perk.hooks` prints them; `perk.hooks pending` lists the rows still
`Pending { id: UNCLASSIFIED }` (271 of the catalog's 324 at HEAD on 2026-11-22),
which the Phase 0 census draft (#6651) has not classified.

**Record and body decode** (`parse_perk`, `decode_perk_epfd` in
`crates/plugin/src/esm/records/misc/magic.rs`)

| # | Item | At HEAD |
|---|---|---|
| D1 | `PRKE` header, three body shapes | Decoded on every game (`parse_perk`); ROADMAP's M24.2 row says the same |
| D2 | `EPFD` per parameter type | Decoded for FO3/FNV (types 1, 2, 3), Skyrim (1, 2, 3, 4, 5, 7) and Fallout 4 (1, 2, 3, 4, 5, 7, 8: `parse_perk_fo4_epfd_shapes`); Starfield and every other game return `PerkFunctionData::None` (§10 Q3) |
| D3 | Per-entry conditions by `PRKC` tab | Decoded into `PerkEntry.condition_tabs` (`parse_perk_splits_conditions_by_prkc_tab`) |
| D4 | Record-level conditions | Shipped (#6652): `PerkRecord.conditions` (`parse_perk_keeps_record_conditions`) |
| D5 | `DATA` Level | Shipped (#6652): `PerkRecord.level` |
| D6 | `DATA` playable / hidden / trait | Shipped; `levelup perk` reads playable (`byroredux/src/commands/gameplay.rs`, PERK-GATE-003) |
| D7 | Quest body stage | Shipped, per game (PERK-DEC-003): `u8` on FO3, FNV and Skyrim, `u16` from Fallout 4 |
| D8 | `NNAM` next perk | Shipped (#6652): `PerkRecord.next_perk` (`parse_perk_reads_next_perk`) |
| D9 | `EPF2` / `EPF3` | Shipped (#6652): `PerkEntryDetails` (`run_immediately`, `replace_default`, `fragment_index`, `button_label`) |
| D10 | `EPFB` entry id (FO4) | Shipped (#6652): `PerkEntryDetails.entry_id` |
| D11 | FO3/FNV embedded activate script | Shipped (#6652): `PerkEntryDetails.script`, decoded by `embedded_script_at` |
| D12 | Starfield layout | Shipped (#6652): `DATA` decodes from the Starfield layout and ranks count `PRRK` blocks (PERK-DEC-009, `parse_perk_starfield_data_is_not_read_in_the_fo3_byte_order` in `magic.rs`); the `EPFD` shapes stay undecoded (D2) |
| D13 | Skyrim `VMAD` perk fragments | Shipped (#6652): `PerkRecord.script_fragments` keyed by the entry's `EPF3` index (`parse_perk_skyrim_fragments_key_on_epf3`) |

**Runtime**

| # | Item | At HEAD |
|---|---|---|
| R1 | Composition | `PerkEntryTable` built from `EsmIndex.perks` per load order, not saved (`registry_completeness_tests.rs`, `PerkEntryTable` row); `compose_entry_point` per [scripting.md](../engine/scripting.md#perk-entry-points-m472) |
| R2 | Dialects | `Fallout3NV`, `Skyrim` and `Fallout4` (`PerkEntryPointDialect`, `profile.rs`; shipped #6657/#6659); the rows of every other game carry `None`, so their table is empty |
| R3 | Consumed hooks | The catalog (`perk.hooks consumed`), not this table: R6 of the PRD standard |
| R4 | Weapon and DT target tabs | Supplied since rev 6: `compose_outgoing_damage` and `compose_damage_threshold` lend the attacker's weapon to `WeaponSubject`, and FNV hooks 56/58 get their target tab. A hook's subjects are listed in its catalog row; Skyrim's and Fallout 4's are `None` until PERK-SUB-001 |
| R5 | Ability body | Shipped (#6654): the actor's `SpellList` follows its `Perks` (PERK-BODY-001, -002, `ability_entry_spell_follows_the_perk`) |
| R6 | Quest body | Shipped (#6654): acquiring the entry's rank starts the quest and sets its stage (PERK-BODY-003); a live save load does not re-run it (`734bcb1fa`) |
| R7 | Value-entry fragments (FO4) | Shipped (#6659): an applied entry with a bound `EPFB` fragment reports its run (PERK-HOOK-008) |
| R8 | Taking a perk | Shipped (#6654): the gate plan (`perk_entry_points/gates.rs`, PERK-GATE-001 to -004) applies the record conditions, level, playable flag and the `NNAM` chain; `levelup perk` calls it, and so, since `e6900ece9` (#7042), does the FO3/FNV installed level-up menu (`byroredux/src/level_up.rs`) |
| R9 | Concentrated Fire | `vats_queue_part` prices each repeat shot (#6422); `concentrated_shot: 1` at both scan sites prices a part's first shot (`systems/vats.rs`) |
| R10 | Composition trace | Shipped (#6654): `perk.compose` calls `compose_entry_point_traced` (`byroredux/src/commands/perk.rs`) |
| R11 | Hook indices in consumers | Shipped (#6657): the dialect owns the indices and the value-function set (PERK-DIA-002, -003) |

### 3.4 Dialect sizes

From the xEdit definitions (see **Sources**): FO3
`wbDefinitionsFO3.pas`, FNV `wbDefinitionsFNV.pas` (`wbPERKEntryPoints`),
Skyrim `wbDefinitionsTES5.pas` and FO4 `wbDefinitionsFO4.pas`
(`wbEntryPointsEnum`), Starfield `wbDefinitionsSF1.pas`.

| Dialect | Games | Hook indices | Numbering shared with |
|---|---|---|---|
| `Fallout3NV` | FO3 | 0–36 | FNV 0–36 |
| `Fallout3NV` | FNV | 0–73 (73 `Reserved`) | — |
| `Skyrim` | Skyrim LE / SE | 0–91 | — (0 is *Calculate Weapon Damage*, as FNV, but the tables diverge from 3) |
| `Fallout4` | FO4 | 0–157 | — (0 is *Mod Breath Timer*) |
| — | Starfield | 0–254 (`wbEntryPointsEnum` in `wbDefinitionsSF1.pas`; runtime out of scope, §10 Q3) | — (0 is *Mod Breath Timer*, as FO4) |

### 3.5 Measured answers

What the censuses answered for the **Phase 0: verify** items while Phases 2 to 4
were built; the requirements cite this section. A fact here is a measurement of the
vanilla masters, not a statement about the original engine's code; where the two
differ, the item stays a verify item (the FO4 priority case).

**Found in Phase 2** (`perk_body_census`, 2026-11-08, vanilla Fallout3/FalloutNV/Skyrim/Fallout4 masters;
these close the Phase 0 verify rows they name):

- *Skyrim Ability rank rule* (PERK-BODY-001): every Skyrim Ability entry is authored at rank 0 and no Ability
  perk has `num_ranks` above 1, so the shared "entry rank == held rank − 1" rule and the CK's "Rank: not used"
  agree on every vanilla perk. FO3 has 8 perks with Ability entries at ranks 0/1/2, FNV 2 (`ActionBoy`,
  `ActionGirl`): the per-rank rule is what they need.
- *Quest entry timing* (PERK-BODY-003): fires on acquiring the entry's rank, one entry per rank
  (`IntenseTraining` authors ranks 0-9 with stages 101-110 of one quest). Every vanilla Quest entry has zero
  condition tabs, so whether tabs gate it is unobservable; they are honoured (fail-closed). The stage byte of an
  FO3/FNV Quest body is a `u8` with fill after it (PERK-DEC-003 note).
- *Skyrim's level byte* (PERK-GATE-002): all 375 `Skyrim.esm` perks author level 0, so the level check applies
  to Skyrim without changing any vanilla perk.
- *`NNAM` versus `num_ranks`* (PERK-GATE-004): a chain's records each carry the total at their rank
  (`IronFist01..05` ×1.2…×2.0, `LightFingers00..80`), so the next rank replaces the held record. Skyrim's chains
  end at a record with no `NNAM`; Fallout 4's are rings whose wrap is the link to a lower-level record in 72 of
  79 rings (the other seven are bounded by "already held").

**Found for Phase 3's subjects** (2026-12-28, vanilla Fallout3, FalloutNV, Skyrim, Dawnguard and Dragonborn masters;
`vanilla_tab_counts_match_the_catalog_subjects`):

- *Skyrim tab subjects* (PERK-SUB-001): UESP's table names them for every hook but 12 and 91, which nothing
  composes. No entry authors more condition tabs than the catalog lists, on any of the five masters; four author
  the owner's tab alone (`LightTouch80`, `RangeOfMovement`, `RangerTakedown`, `ScribeCounter`).
- *Weapon-tab conditions* (PERK-SUB-003): the weapon and item tabs test `HasKeyword`, `GetIsID`, `IsInList` and
  `IsWeaponSkillType`, plus one entry's function 721 on Skyrim hook 84, which nothing composes. Skyrim's
  `IsWeaponSkillType` reads the `WEAP` `DNAM` skill at offset 76 (`Backstab`, `DBBackstab`).

**Found in Phases 3 and 4** (`perk_entry_census` and `CENSUS_ENTRY_POINT=<n>` on
`Fallout4.esm`, `Skyrim.esm`, `FalloutNV.esm`, `Fallout3.esm`, 2026-11-09):

- *FO4 weapon-damage hook* (PERK-HOOK-010): 35, *Mod Weapon Attack Damage*. `Fallout4.esm` authors 154 entries on it, every
  weapon-class perk among them (`Rifleman`, `Gunslinger`, `HeavyGunner`), with `HasKeyword` weapon-type conditions on tab 1;
  hook 93, *Mod Typed Weapon Attack Damage*, holds four entries, all scoped by `EPIsDamageType` on tab 2 (`NuclearPhysicist`,
  `LegendaryRadioactivePerk`, `crRangedDmgPerk`), so it is a damage-type modifier and waits on a damage-type model.
- *FO4 tab subjects on hook 35* (PERK-SUB-001): tab 1 is the weapon (`HasKeyword`, 108 conditions) and tab 2 the target
  (`GetIsSex`, `GetInFaction`, `GetIsID`, `GetDead`, `HasKeyword` on the target). Hook 14, *Activate*, authors tab 1 conditions on
  the activated reference (`HasKeyword`, `GetValue`, `GetDead`). Hooks 9 and 10 have no vanilla entry in `Fallout4.esm`.
- *FO4 actor-value operand*: Add / Set / Multiply AV Mult entries name an `AVIF` record (`EPFT` 8, `wbActorValue`; the census
  reads `avif: 2121` = `0x849`), where FO3 / FNV and Skyrim name an index. `PerkEntryPointDialect::actor_value_is_form_id`
  is the dialect row.
- *FO4 priority case* (PERK-DIA-004): the census finds hooks 4, 11, 35, 36 and 58 carrying a Set Value entry beside entries at
  other priorities, so an observable case exists, but which entry wins is the original engine's behaviour and a data census
  cannot show it. Until an in-game count settles it, the dialect applies the FO4 CK text (the lower number applies last,
  descending order) as Q2 decides; the verify item stays open.
- *Hook 8, FO3 / FNV* (§10 Q6): every vanilla entry is a multiplier (`Gunslinger`, `Commando`, `Sniper` ×1.25, `Fast Shot` ×0.8,
  `Trigger Discipline` ×1.2, `MS08RewardPerk` ×1.1), identical on both games. They compose onto the VATS chance, which the
  scan holds to `fVATSMaxChance` again; whether the original caps after the perk is not sourced. What "Broken as of 1.1.0035"
  means, and the community fix that addresses it, are still unfound, so the fix entry cites the GECK note alone.
- *Concentrated Fire's repeat count* (PERK-HOOK-003): the scan cannot know which shot of a part a queue holds, so
  `vats_queue_part` composes the flag and prices each repeat (#6422); the scan keeps the first-shot chance.

---

## 4. Goals and non-goals

### 4.1 Goals

- **PERK-G-001 — Zero decode mismatches.** The census harness reports no
  shape mismatch on any in-scope master (§7.2, scenario 1).
- **PERK-G-002 — Every authored hook classified.** Every hook a vanilla master
  authors at least one entry for has a hook-catalog state other than Pending
  by the last phase.
- **PERK-G-003 — Every body acted on.** Quest and Ability entries take effect
  when their perk is held; no body type has zero consumers.
- **PERK-G-004 — Taking a perk honours its gates.** A perk the record says is
  unavailable cannot be taken through the engine's level-up path.
- **PERK-G-005 — Explainable.** For any actor and hook, one console command
  shows which entries applied, in what order, and why any did not.
- **PERK-G-006 — Fallout 4 joins.** FO4's dialect is decoded and composed with
  the same composer as FO3/FNV and Skyrim, with no FO4 branch in a consumer.

### 4.2 Non-goals

- **PERK-NG-001.** Oblivion. It has no `PERK` record (the record list in
  UESP *Oblivion Mod:Mod File Format* has none); its skill mastery perks are game-setting driven
  (`fPerkSneakAttack…Mult`, `iPerkBlockDisarmChance`, … in the CS wiki) and
  belong to the CHARAL Oblivion ruleset.
- **PERK-NG-002.** Building the calculation behind a Blocked hook (critical
  hits, limb damage, disposition, terminal hacking, karma, addiction). The hook
  is catalogued Blocked with the owning milestone; that milestone composes it.
  *Adjust Limb Damage* (FO3/FNV 6, the player's own limbs per GECK *Entry
  Point*) is owned by the VATS PRD's
  [VATS-PERK-006](vats.md#57-perk-hooks-vats-perk).
- **PERK-NG-003.** A level-up menu or perk-chart screen. Menus are M48; this
  PRD gates the data and the gate plan every path that takes a perk calls:
  `levelup perk` and, since `e6900ece9` (#7042), the FO3/FNV installed level-up
  menu (`byroredux/src/level_up.rs`). A Skyrim or Fallout 4 perk-chart screen
  stays out of scope.
- **PERK-NG-004.** The extender perk API (`GetNthEntryValue`,
  `SetNthPerkEntryValue1`, …). The SDK compatibility table owns extender
  functions ([LMC-SCR](legacy-mod-compatibility.md#54-scripts-lmc-scr)).
- **PERK-NG-005.** Bug-for-bug reproduction of hooks the original shipped
  broken, unless a built-in fix entry records the decision
  ([LMC-NG-009](legacy-mod-compatibility.md#42-non-goals)); see §10 Q6.
- **PERK-NG-006.** Fallout 76: no ESM stub and no cell loading
  ([game-compatibility.md](../engine/game-compatibility.md#fallout-76)), so no
  actor ever holds a perk.

---

## 5. Requirements by area

### 5.1 Decode residue (`PERK-DEC`)

- **PERK-DEC-001.** The record-level `CTDA` list (the conditions before the
  first `PRKE`, xEdit `wbConditions` on `PERK` in the FO3, FNV, TES5 and FO4
  definitions; Starfield's definition has none at record level, its
  conditions sit in each `PRRK` rank block) MUST be stored on `PerkRecord`,
  its FormIDs passed through `remap_fid` as the entry conditions' are. Shipped
  in #6652 (§3.3 D4).
- **PERK-DEC-002.** The `DATA` level byte ("Min Level" in xEdit FNV, "Level" in
  TES5 and FO4) MUST be stored on `PerkRecord`. Shipped in #6652 (D5).
- **PERK-DEC-003.** A Quest body's stage MUST be read per game as the data
  carries it: one byte on Fallout 3, Fallout: New Vegas and Skyrim, and the 16-bit
  field on Fallout 4 and later. xEdit declares `Quest Stage` as `itU16` in the FO3,
  FNV, TES5 and FO4 definitions, and the vanilla data contradicts it on the first
  three: `perk_body_census` (2026-11-08) finds fill in the byte after the stage
  (`0xCD`, `0x61`, `0x6C`), so the 35 FO3 and FNV Quest entries read as 16-bit name
  no stage of their quest while the low byte names one in every case, and Skyrim is
  the same (#6784). Fallout 4 is the only game whose high byte is data (104 of its
  Quest entries name a stage as 16-bit, up to 1610). Tests:
  `parse_perk_quest_stage_is_u16` (Fallout 4, stage 300 round-trips),
  `parse_perk_skyrim_quest_stage_is_u8_with_unused_tail` and
  `parse_perk_fo3nv_quest_stage_is_u8_with_fill_tail`. The deviation from xEdit is
  §6 row 10. Shipped in #6652 and #6654 (D7).
- **PERK-DEC-004.** `NNAM` ("Next Perk", xEdit TES5 and FO4) MUST be stored on
  `PerkRecord` as a FormID passed through `remap_fid`. Shipped in #6652 (D8).
- **PERK-DEC-005.** `EPF3` MUST decode into typed flags: `Run Immediately` and
  `Replace Default` (a `u16` of flag bits in xEdit's TES5 and FO4 `EPF3`),
  plus Skyrim's `u16` `Fragment Index`; on FO3/FNV `EPF3` is a single `u16`
  `Run Immediately` boolean (xEdit FO3 and FNV). Shipped in #6652 (D9).
- **PERK-DEC-006.** On FO4, `decode_perk_epfd` MUST decode parameter types 1,
  2, 3, 4, 5, 7 and 8 with the shapes of xEdit's FO4 `EPFD` union, where type 2
  under functions 5 / 12 / 13 / 14, and type 8 (`AVIF`, which FO4's `EPFT` enum
  adds and Skyrim's lacks), are an `AVIF` FormID plus a float (FO4
  `wbEPFDDecider` maps type 2 under those functions to case 8; FO4
  `wbActorValue` is a FormID to `AVIF`, not Skyrim's float-encoded index).
  Shipped in #6652 (D2).
- **PERK-DEC-007.** On FO4, the entry's `EPFB` ("Perk Entry ID (unique)", `u16`)
  MUST be stored on the `EntryPoint` body. Shipped in #6652 (D10).
- **PERK-DEC-008.** On FO3/FNV, the embedded script of an activate entry MUST
  be decoded by `embedded_script_at` into the `ScriptRecord` the M47.3
  interpreter runs for result scripts. The block follows `EPF3` and is the
  sub-record set of a standalone script — `SCHR`, `SCDA`, `SCTX`, `SLSD` +
  `SCVR` locals, `SCRO` / `SCRV` references (xEdit `wbEmbeddedScriptPerk` in
  `wbDefinitionsFNV.pas`, `wbEmbeddedScript` in `wbDefinitionsFO3.pas`).
  Shipped in #6652 (D11).
- **PERK-DEC-009.** On Starfield, `parse_perk` MUST NOT report `is_trait`,
  `num_ranks`, `playable` or `hidden` from the FO3/FNV byte order: Starfield's
  `DATA` is category, skill group, crew requirement, flags (Trait, Playable
  and Hidden are bits of the last byte), and its entries sit
  inside `PRRK`…`PRRF` rank blocks (xEdit `wbDefinitionsSF1.pas`, `PERK`).
  Shipped in #6652 (D12): the fields decode from the Starfield layout.
- **PERK-DEC-010.** The census harness (`examples/perk_entry_census.rs`) MUST
  accept FO4's shapes (PERK-DEC-006), and its per-master `mismatches: N` line
  MUST read zero on `Fallout3.esm`, `FalloutNV.esm`, `Skyrim.esm` (LE and SE)
  and `Fallout4.esm`. On `Starfield.esm`, whose `EPFD` shapes and `PRRK` rank
  blocks this PRD does not decode (§10 Q3), the census MUST count those
  entries as undecoded, apart from mismatches. Shipped in #6652, the issue
  whose exit is a zero-mismatch census.
- **PERK-DEC-011.** On Skyrim, the `VMAD` fragment section (xEdit TES5
  `wbVMADFragmentedPERK`: a version byte, a file name, then per fragment a
  `u32` index, one unknown byte, the script name and the fragment name) MUST
  decode into `PerkRecord.script_fragments`, each keyed by the index that an
  activate entry's `EPF3` `Fragment Index` (PERK-DEC-005) names. The CK
  places these fragments on activate entries ("which is where these
  fragments reside", CK *Perk Fragments*). xEdit names both fields
  "Fragment Index" and states no link between them; **Phase 0: verify** that
  every fragment's index equals one activate entry's `EPF3` index, by a
  `Skyrim.esm` census like `perk_fragment_census`'s FO4 `EPFB` match. The decode
  shipped in #6652 (D13); the census is still open.
- **PERK-DEC-012.** `EPF2` MUST decode into the activate choice's button label:
  an lstring on Skyrim and FO4, a string on FO3/FNV (xEdit TES5 and FO4
  `wbLString(EPF2, 'Button Label')`, FO3 and FNV `wbStringKC`). Shipped in
  #6652 (D9).

### 5.2 Dialect and translation boundary (`PERK-DIA`)

- **PERK-DIA-001.** `PerkEntryPointDialect` MUST gain a `Fallout4` variant set
  on `CharacterRulesProfile::FALLOUT4`, with the numbering of xEdit's FO4
  `wbEntryPointsEnum` (§3.4). Shipped (R2).
- **PERK-DIA-002.** A consumer outside `perk_entry_points` MUST NOT name a
  per-dialect hook index: it names the calculation, and the dialect maps it to
  an index in one table per dialect (the `BarterModel::perk_hooks` row is the
  existing shape). Shipped in #6657 (R11). This is
  the translation boundary of CHARAL: the per-game difference is the dialect
  row, never a branch in combat, encumbrance or barter.
- **PERK-DIA-003.** The value-function set MUST be a property of the dialect
  (FO3/FNV 1–7; Skyrim and FO4 1–7 and 12–14, per the function enums of their
  xEdit definitions). Shipped in #6657 (R11).
- **PERK-DIA-004.** The composition order MUST be a property of the dialect.
  The FO3/FNV and Skyrim order (ascending priority, ties by perk order then
  entry order) is decided in [scripting.md](../engine/scripting.md#perk-entry-points-m472)
  and is not reopened. The FO4 CK says "a perk entry with a lower numbered
  priority will take precedence"
  (FO4 CK *Perk*),
  the opposite of Skyrim's CK text. `perk_entry_census`
  (2026-11-09) finds `Fallout4.esm` hooks carrying a Set Value entry beside
  entries at other priorities (4, 11, 35, 36, 58), the only case where the
  order is observable, but which entry wins is the original engine's behaviour
  and a data census cannot show it (§3.5). **Phase 0: verify** it with an
  in-game count; until then the dialect applies the FO4 CK text as §10 Q2
  decides.
- **PERK-DIA-005.** The FNV subtract-table hooks (53, 56, 58) MUST stay a
  property of the `Fallout3NV` dialect, and the `Fallout4` dialect MUST have
  none: xEdit's FO4 definition declares one function enum and no per-hook
  label table (FNV's is `wbPERKFunctionNames`, whose `epftSubtract` row reads
  "Subtract Value" for function 1, selected per hook by the `FunctionTable`
  column of `wbPERKEntryPoints`).

### 5.3 Condition subjects (`PERK-SUB`)

- **PERK-SUB-001.** Each Consumed hook's catalog row MUST list the subject of
  every tab above 0. For FO3 and FNV the source is xEdit's `wbPERKEntryPoints`
  condition column (`epcWeaponTarget`, `epcAttackerAttackerWeapon`, …, with
  the tab captions of `wbPERKCondition`); `wbDefinitionsFO3.pas` declares the
  same table for hooks 0–36, identical to FNV's rows 0–36. For Skyrim the source
  is the "Condition Types" column of UESP *Skyrim Mod:Mod File Format/PERK*
  (§3.5). For FO4 xEdit has no such table, so **Phase 0: verify** each consumed
  hook's tab subjects against the FO4 CK entry-point pages and the census's
  per-tab condition functions (`CENSUS_ENTRY_POINT=<n>`).
- **PERK-SUB-002.** On the weapon-damage and Damage Threshold hooks, the
  attacker's equipped weapon MUST be supplied as the weapon tab's subject,
  and on the Damage Threshold hooks 56 and 58 the target tab's subject MUST
  be supplied as well (xEdit FNV `wbPERKEntryPoints` gives both
  `epcWeaponTarget`: Perk Owner, Weapon, Target). Hook 56's owner is the actor
  hit, and its Target tab names the attacker: `CENSUS_ENTRY_POINT=56` on
  `FalloutNV.esm` lists two tab-2 entries, Stonewall ("against all Melee Weapons
  and Unarmed attacks") and Hit the Deck ("against any and all Explosives"), both
  `IsWeaponSkillType`, which only reads as the attack if Target is the attacker. A
  bare-handed actor's weapon is the `Fists` record (`0x1F4`, skill 45 Unarmed, in
  `Fallout3.esm` and `FalloutNV.esm`); that the original lends it is inferred from
  the record and those descriptions, not from a source that says so. A creature's
  natural attack has no weapon form, so its weapon tabs are Subject-gated. The
  mechanism is §10 Q4. Shipped in rev 6 (R4).
- **PERK-SUB-003.** A weapon subject MUST answer the weapon-form conditions the
  census finds on weapon tabs (Phase 0 lists them) and MUST be Unmodelled for
  any condition on per-instance weapon state it cannot answer, never a guessed
  value.
- **PERK-SUB-004.** Unmodelled conditions MUST continue to keep an entry from
  firing (`tabs_pass`), as decided in [scripting.md](../engine/scripting.md#perk-entry-points-m472).

### 5.4 Hooks (`PERK-HOOK`)

- **PERK-HOOK-001.** The hook catalog MUST exist as data in
  `crates/scripting/src/perk_entry_points`, one row per hook index per
  in-scope dialect, carrying the xEdit name, the §3.1 state, the consuming
  call site or the reason, and the tab subjects. A unit test MUST assert that
  every hook constant in the module has a row, and every Consumed row names
  its call site as a `path::function` whose source a scan test finds calling
  a `compose_*` function. Shipped in #6654.
- **PERK-HOOK-002.** The GECK's "Not Implemented" hooks (Adjust Range Penalty,
  Calculate Inventory AP Cost, Calculate Weapon Range, Get Bad Karma, Get Good
  Karma, Get Should Assist, Get Should Attack — GECK *Entry Point*)
  MUST be catalogued Inert on `Fallout3NV`, with that page as the source.
  Shipped in #6654.
- **PERK-HOOK-003.** FO3/FNV *Has Concentrated Fire* (33) MUST be composed from
  0 when VATS opens; when the result is non-zero, the VATS scan MUST pass the
  queued shot's repeat count as `concentrated_shot` instead of 1 (GECK: "If
  the value is modified to be non-zero, the player will be able to use
  concentrated fire"; *VATS Settings* `iVATSConcentratedFireBonus`). What
  counts as the same target part for the repeat count is the VATS PRD's
  [VATS-PERK-001](vats.md#57-perk-hooks-vats-perk), not this ID. Today
  `has_concentrated_fire` composes the hook and `vats_queue_part` prices each repeat
  shot at the same part (#6422); the scan still prices a part's first shot.
- **PERK-HOOK-004.** FO3/FNV *Player Kill AP Reward* (35) MUST compose the AP
  restored when a VATS sequence ends with at least one kill, from a base of 0
  (GECK: "Modifies the AP reward from 0 to another value"). Its tabs 1 and 2
  are weapon and target (xEdit FNV `epcWeaponTarget`), and both are supplied:
  the attacker's weapon as PERK-SUB-002 lends it, and the victim. Shipped in
  #6657 (catalog row: consumed at `vats_sequence_end_system`).
- **PERK-HOOK-005.** FNV *Action Point Regen* (39) and *Action Point Cost* (40)
  SHOULD compose the AP regeneration and the VATS AP cost, which the VATS
  PRD consumes ([VATS-PERK-004 and -005](vats.md#57-perk-hooks-vats-perk)).
  *Calculate Weapon Attack AP Cost* (3) is not the VATS cost: the GECK runs it
  "when the player attacks outside of VATS", and it is catalogued on its own
  row. The GECK leaves the descriptions of 39 and 40 blank; the vanilla
  entries and their perks' descriptions settle that 39 multiplies the AP
  regeneration rate and 40 the cost of one queued attack
  ([VATS design § Runtime status](../engine/vats.md#runtime-status)). Both carry
  a weapon tab (xEdit FNV `epcWeapon`). Hooks 39 and 40 shipped in `db042e899`
  (`compose_action_points`, called by `pool_regen_tick_system` and
  `resolve_weapon` in `byroredux/src/systems/vats.rs`); hook 3 is still Pending
  with this ID.
- **PERK-HOOK-006.** *Add Leveled List On Death* (FO3/FNV 21, Skyrim 9, FO4 9)
  MUST add the entry's leveled list to the victim's inventory when the
  perk owner kills it, without running the inventory-add script events (GECK:
  "Adds to the inventory of the target without causing OnAdd blocks to run").
  Shipped in #6657 (catalog row: consumed at `add_death_leveled_lists`).
- **PERK-HOOK-007.** *Activate* (FO3/FNV 27, Skyrim 14, FO4 14) with
  *Add Activate Choice* MUST offer one extra choice labelled by `EPF2`
  (PERK-DEC-012) when the player activates a reference whose tabs pass; with
  *Run Immediately* it runs without a choice, with *Replace Default* the
  default activation does not run (CK *Perk Entry Point*, *Activate*). Only
  the player's activations run these entries (GECK *Entry Point*: "Run when
  the player activates something"; CK *Perk Fragments*: "NPCs won't run
  activate entry point perk entries"). On FO4 the sources disagree on *Run
  Immediately*: the FO4 CK's entry-point template repeats "run in addition to
  the default activation", its *Perk Fragments* page says the fragment "is
  run every frame conditions are met"; **Phase 0: verify** which, from what
  the vanilla Run Immediately fragments (the FO4 activate fragments
  `perk_fragment_census` lists) do with `akTargetRef`, or, if their bodies
  do not settle it, an in-game count of how often one runs per activation.
  The surface is §10 Q5.
- **PERK-HOOK-008.** When a composition applies an FO4 entry whose `EPFB` has a
  bound fragment, the composer MUST report the run (`report_perk_entry`), per
  the CK's "Value entries: Run whenever conditions are met"
  (FO4 CK *Perk Fragments*).
  Shipped in #6659 (R7).
- **PERK-HOOK-009.** Skyrim's spell-applying hooks (*Apply Combat Hit Spell*,
  *Apply Bashing Spell*, *Apply Sneaking Spell*, …) SHOULD cast the entry's
  spell on the subject the CK names when the triggering event happens, through
  `magic_effects::cast_spell` (`crates/scripting/src/magic_effects.rs`). Each
  hook is its own catalog row; one not built is Pending with this ID. The
  unbuilt rows are tracked by #8153.
- **PERK-HOOK-010.** The FO4 dialect's carry-weight (*Set Max Carry Weight*,
  10) and weapon-damage hooks MUST be composed at the same call sites as the
  other dialects' (`encumbrance.rs`, `combat.rs`) through PERK-DIA-002.
  xEdit FO4 names 35 *Mod Weapon Attack Damage* and 93 *Mod
  Typed Weapon Attack Damage* and the FO4 CK entry-point template leaves both
  descriptions blank; the census settles it: the outgoing weapon-damage
  calculation is 35 (154 `Fallout4.esm` entries, every weapon-class perk
  among them), and 93 is a damage-type modifier scoped by `EPIsDamageType`,
  which waits on a damage-type model (§3.5).
- **PERK-HOOK-011.** Skyrim's *Adjust Limb Damage* (4) and *Calculate Mine
  Explode Chance* (3), which the CK *Perk Entry Point* marks "Not Used", MUST
  be catalogued Inert on `Skyrim`, with that page as the source. Shipped in
  #6654.
- **PERK-HOOK-012.** Picking an activate choice, or a *Run Immediately* entry
  firing, MUST run what the entry carries: on FO4 the fragment bound to its
  `EPFB` (`report_perk_entry`); on Skyrim the fragment its `EPF3` index binds
  (PERK-DEC-011), reported the same way; on Skyrim and FO4 the `EPFT` 4
  spell, cast on the activated reference ("The contact spell to apply to the
  target", CK *Perk Entry Point*, *Activate*); on FO3/FNV the embedded
  script (PERK-DEC-008). Shipped for FO3/FNV and Skyrim in #6657 (`683d9a92b`, per the ROADMAP M24.2
  row); the FO4 leg is open (#6659).

- **PERK-HOOK-014.** An FO3 / FNV hook that only a vanilla perk asks for, with no other requirement here, MUST be
  in one of two states. Where the engine has no calculation for it to modify, it is Blocked and names the issue that
  owns the mechanic (PERK-NG-002), whose work composes it. Where the engine has the calculation, it is Pending with
  this ID until composed; it is not Blocked. Composed (none is left Pending):
  - *Calculate My Critical Hit Damage* (2), over the critical of a sneak attack, the engine's only critical;
  - *Calculate Mine Explode Chance* (4), at a placed mine's trigger, for the player. A chance of 0 trips nothing;
    no vanilla entry authors one between 0 and 100, and the engine rolls none (it trips). Scripted floor traps,
    which Light Step's description also names, are not covered;
  - *Modify Positive Chem Duration* (25), when a chem is used: a chem is an ingestible of equip type *Chems* (10,
    GECK *Equip Type*), and its beneficial effects are those whose `MGEF` is not flagged *Hostile* (GECK
    *Ingestible*);
  - *Modify Run Speed* (42), on the player's running speed. No NPC has a running gait;
  - *Modify Attack Speed* (43), over the attack cooldown (player, combat AI, scripted fire) and the VATS playback
    speed. Attack animations outside VATS are not sped up;
  - *Modify Radiation Consumed* (44), on the radiation a used item carries (its damage to `RadiationRads`);
  - *Modify Light Items* (55), a flag on the total carried weight. "A weight of 2 or less weigh half as much" is
    the perk's own description; no game setting for either number was found;
  - *Ignore Locked Terminal* (20), when the player attempts a locked-out terminal: a Fallout 3 / New Vegas
    terminal's hack difficulty is its `TERM` `DNAM` tier (0/25/50/75/100/Requires Key), the player's Science is
    gated against it, a failed hack locks the terminal out (`LockOverride::LockedOut`), and this flag grants one
    extra attempt (Computer Whiz), spent on a second failure;
  - *Ignore Broken Lock* (32), when the player attempts a broken lock: a Fallout 3 / New Vegas pick under the
    lock's Lockpick tier breaks the lock (`LockOverride::Broken`), and this flag grants one extra attempt
    (Infiltrator), spent on a second failure;
  - *Modify Addiction Chance* (23), on an FO3 / FNV ingestible whose *Addiction Chance* and *Withdrawal Effect*
    (`SpellType::Addiction`) are both authored: the GECK *Addiction Formula* composes through this hook — the
    authored fraction through *Modify Addiction Chance* (ChemResistant ×0.5), or with a `UMON` usage monitor
    `(usage - fAddictionUsageMonitorThreshold) / 100` once the active uses reach the threshold — and a hit adds
    the withdrawal spell to the player's `SpellList` (its constant modifiers are the withdrawal effects) and
    counts `Times Addicted`;
  - the unarmed special moves (#8140): *Has Unarmed Forward Power Attack* (61, `LegionAssault`), *Has Unarmed
    Back Power Attack* (62, `RangerTakedown`, its weapon and target tabs supplied), *Has Unarmed Counter Attack*
    (64, `ScribeCounter`, its weapon and target tabs supplied), and *Has Unarmed Left / Right Power Attack* (65
    / 66, `KhanTrick`) are flags composed from 0 when the player attacks directionally unarmed or immediately
    after blocking a melee/unarmed hit; a true flag makes the swing that move and marks the directional power
    attacks `HitEvent::power_attack`. *Has Paralyzing Palm* (29, `ParalyzingPalm`) is the same flag form,
    composed from 0 on an unarmed V.A.T.S. hit, which rolls `fVATSParalyzePalmChance` and casts the default
    `PerkParalyzingPalm` spell (`0x6B20B`, a 30-second Paralysis archetype effect that excludes robots through
    its own condition); `GetVATSValue Is Paralyzing Palm` answers that strike;
  - *Adjust Book Skill Points* (11), on reading a FO3 / FNV skill book (`BOOK` `DATA` byte 1 is its skill index
    mapped to the `0x4B0` AVIF block, base one point): the skill rises permanently in `ActorValues`'s
    permanent layer through the hook (Comprehension adds 1.0) and the book is consumed;
  - *Has Jury Rigging* (48) and *Modify Item Damage* (68) (#8147), over FO3 / FNV item condition: a player's
    weapon loses `fDamageToWeaponValue` (0.2 in `FalloutNV.esm`) item health per shot and worn armor the same
    default per damaging hit, scaled by the record's authored health and composed through hook 68
    (`RegularMaintenance` ×0.5, `FullMaintenance` ×0.25, `BuiltToDestroy` ×1.15); field repair (`inv.repair`
    and the inventory module's direct action) is gated by hook 48 (`JuryRigging` Set 1.0), consumes a similar
    donor copy and restores condition by the GECK *Item Repair Formula* with the load order's
    `fRepairMin`/`fRepairMax`/`fRepairScavengeMult` and the player's Repair skill, capped at 100%;
  - *Modify Chance for Ammo Item* (57) (#8148), over FO3 / FNV ammunition case recovery: firing rolls the
    ammo record's authored `DAT2` consumed percentage (0–100) with the session's deterministic RNG and, on
    success, adds its casing form; hook 57 composes the percentage with the firing weapon on tab 1
    (`HandLoader` ×2 for Guns, `VigilantRecycler` ×2 for Energy Weapons), clamped to 0–100;
  - *Mysterious Stranger* (28) and *Miss Fortune* (41), with *VATS HelperChance* (67) (#8141), at the end of a
    FO3 / FNV V.A.T.S. sequence: when the player holds a helper flag (28 FO3 / FNV, 41 FNV) and the last struck
    target is alive at or below `iVATSStrangerMaxHP` (150), `fVATSStrangerOdds` (0.1 in both masters) composed
    through hook 67 (`VATSHelperChallengePerk`, "Friendly Help", ×2) is rolled on the session's VATS die; a hit
    calls one helper (a second die chooses between 28 and 41 when both are held), increments its Pip-Boy misc stat
    (`Mysterious Stranger Visits` / `Miss Fortunate Occurrences`) and queues its unique weapon's authored shot
    damage (`MysteriousStranger44Magnum` 9000, `WeapNVMissFortuneGun` 10) against the target through
    `PendingTrapHits`. The helper NPC's scene and Miss Fortune's scripted status effects are not modelled;
  - *Has Meltdown* (46) (#8141), on a player kill with an Energy Weapon (`WEAP` `DNAM` skill code 34): the load
    order's `DOBJ` default object 24 (`MinePlasmaExplosion`, `0x0007078C` in `FalloutNV.esm`: 150 damage, 192
    radius) explodes at the victim with the placed mines' linear blast falloff, queuing a `TrapHit` on every live
    actor in radius (player and bystanders included, the victim excluded), and a death the blast causes triggers
    another explosion. Explosion visuals and force are not modelled;
  - *Calculate Gun Spread* (34) and *Modify Aiming Move Speed* (54) (#8142), over the Fallout: New Vegas player
    gun-spread formula (`GunSpreadModel::FALLOUT_NEW_VEGAS`, the load order's
    `fRunningSpreadPenalty`/`fWalkingSpreadPenalty`/`fStandingSpreadPenalty`/`fUnaimedSpreadPenalty`/
    `fCrippledArm*SpreadPenalty`/`fWobbleToSkillConversion`/`fMinGunSpreadValue`/`fWeapStrengthReqPenalty`/
    `fWeapSkillReqPenalty` settings): aimed/standing/moving/sneaking and crippled-arm terms, weighted by
    `1 − fWobbleToSkillConversion × skill / 100` and floored at `fMinGunSpreadValue`, are composed through hook
    34 after that floor (`FastShot` ×1.2, `TriggerDiscipline` ×0.8 on the weapon tab, `NVWeaponSpreadPenalty1`
    Add 1, `NVSteadyChemPerk` Set 0); hook 54 (`RunNGun` ×2) divides the movement penalty (never below 1) and
    scales the player's movement speed while aiming. Each player gun shot deflects by
    `(PlayerSpread + WeaponMinSpread) * 0.0175` radians in a deterministic `StoryManagerRng` cone; `GetWeaponAnimType`
    (CTDA 108) is modelled so `RunNGun`'s `== 4` weapon-type condition evaluates. NPC shots still fire straight;
  - *Modify Weapon Strength Req* (53) (#8142), over the weapon's FNV `DNAM` Strength Requirement (offset 168):
    hook 53 subtracts (`WeaponHandling` −2, floored at 0) and each point of the actor's Strength under the
    modified requirement adds `fWeapStrengthReqPenalty` (0.025) to the gun spread. The associated-skill requirement
    is not decoded and its term is 0;
  - *Reload Speed* (37) and *Equip Speed* (38) (#8142), over FNV weapon handling: a gun's magazine is its `DATA`
    `clip_size`, each shot spends one round, and the last round starts a reload of `DNAM` offset 92's Reload Time
    (fallback 2 s) divided by hook 37 (`RapidReload` ×1.25), rejecting fire until it completes and refilling from
    the inventory; switching weapons starts an equip delay of the engine-policy 0.5 s divided by the weapon's
    Animation Multiplier and hook 38 (`QuickDraw` ×1.5). There is no manual reload input or equip animation; the
    magazine counter reads the inventory's total rounds rather than removing rounds into a separate clip;
  - *Modify Throwing Velocity* (59) and *Adjust Explosion Radius* (72) (#8143), over FO3 / FNV thrown weapons and
    projectile explosions: a thrown weapon is an ammo-less `WEAP` whose `DNAM` animation type is Grenade Throw (10)
    or Thrown (13); the player's Attack throws one carried copy along the camera's aim, spending it through the
    inventory path, at the `PROJ` `DATA` speed composed through hook 59 with the weapon on tab 1 (`HeaveHo` ×1.5,
    `LooseCannon` ×0.75 when `IsInList` `PerkLooseCannonWeapons` passes). The shot rides the shared straight-line
    projectile flight (the `PROJ` gravity field is not applied); a projectile whose `PROJ` `DATA` carries the
    *Explosion* bit and an `EXPL` detonates on impact or when its `alt_trigger_timer` fuse expires, hitting every
    living actor in its radius (player included) with the mine blast falloff through `PendingTrapHits`. The player's
    projectile explosion radius is composed through hook 72 (`SplashDamage` ×1.25, weapon on tab 1), scaling the
    inner and outer radii together. No throw animation, arc, bounce, mine placement, explosion visuals or force are
    modelled; NPC throwing and placed-mine/Meltdown radius scaling are not covered;
  - *Calculate My Critical Hit Chance* (1) and *Modify Enemy Critical Hit Chance* (36) (#8139), over the FO3 / FNV
    critical-hit roll: a weapon hit's critical chance is `fWeaponConditionCriticalChanceMult × WeaponCondition ×
    CritChance × WeaponMultiplier` (the `CritChance` actor value, `fAVDCritLuckMult × Luck` capped by the derived row,
    plus modifiers such as Finesse; `CRDT` Crit % Mult divided by Attack Shots/Sec for an automatic weapon; the
    condition fraction scales the condition term), composed through hook 1 with the attacker's weapon on tab 1 and
    the target on tab 2 (`SetLasersForFunPerk` adds 2 / 4 for Energy Weapons, `LaserCommander` adds 10 for its laser
    list, `Ninja` multiplies melee/unarmed by 1.15), then plus `fVATSCriticalChanceBonus` on a V.A.T.S. attack, then
    through the target's hook 36 (`MS03DreamCrusherPerk` "Dream Crusher" ×0.5). A weapon whose Crit % Mult is 0 never
    critically hits. A hit rolls the chance on `StoryManagerRng`; a critical adds the weapon's `CRDT` Critical Damage
    (or unarmed `damage × fCombatUnarmedCritDamageMult`) composed through hook 2 (`BetterCriticals` ×1.5), before the
    damage funnel's defenses, and a sneak attack's already-guaranteed critical is not added twice. Each landed
    V.A.T.S. round rolls its own chance and sets `GetVATSValue Is Critical` when a round is critical. The critical
    effect spell, the bonus's separate DR bypass, explosion/trap criticals and non-FO3/FNV critical systems are not
    modelled;
  - *Knockdown Chance* (52) (#8139), over an attack's on-hit knockdown roll: the chance starts at 0 and is composed
    through hook 52 with the weapon on tab 1; `SuperSlam` sets 0.15 for one-handed/unarmed melee and 0.30 for
    two-handed melee through its `IsWeaponInList` (CTDA 399, newly modelled: `WeaponsAutomaticMeleeLIST` excluded,
    `WeaponListMeleeALL` required) and `GetWeaponAnimType` conditions. A successful `StoryManagerRng` roll queues the
    existing `PushActorRequest` knockdown on a living non-player target with the engine-policy force 100; the
    player is never knocked down by this path. The hook runs on weapon hits (so shotgun knockdown perks can use it
    too) and no source gives a perk knockdown's force.
  - *See Enemy Health* (47) (#8156), a player flag starting at zero. LivingAnatomy sets it to one,
    enabling the [compact bar for the actor under aim](enemy-health-hud.md#3-core-model).

  Blocked: hook 51 (#8150); *Modify Recovered Health* (12), which the GECK runs on the natural healing rate, and
  nothing regenerates Health (#8151); the companion perception hooks 69, 70 and 71, which need compass enemy
  markers and target and item highlighting (#8152). SNK-PERK-006 held those three Pending until the sneak
  design's verify item V19 settled what they do.

- **PERK-HOOK-013.** The experience hooks MUST be composed where the engine grants the experience they name.
  Fallout 4 *Mod Exp* (22), "Modifies all EXP earned by the perk owner" (FO4 CK entry-point template), and FO3 / FNV
  *Adjust Experience Points* (9), "Run when the player gains any experience" (GECK *Entry Point*), compose over a
  kill's reward and over a script's non-direct grant (`PendingPlayerXp`, `byroredux/src/combat/experience.rs`
  `modified_experience`, through `PerkCalculation::ExperienceGain`), after the Intelligence factor and before the one
  rounding; `abDirect` "will bypass any XP modifiers applied to the player" (CK *RewardPlayerXP*) and skips them.
  The other three Fallout 4 hooks are Pending under this ID until the engine grants their experience:
  *Mod Kill Experience* (82, "the experience earned from killing enemies"; Fallout 4 has no kill-experience model
  in the engine), *Mod Exp Location* (120, "when discovering a new location") and *Mod Exp Speech* (121, "when
  passing a Charisma-based dialogue challenge"; tab 1 is the persuaded NPC, which `PerkMagLiveNLove04` and `-07`
  test with `GetIsSex`). The census (`perk_entry_census`, `Fallout4.esm`, 2026-12-15) puts 40 entries on 22, all
  *Multiply Value*: the temporary bonuses (Well Rested ×1.1, Lover's Embrace ×1.15, Quiet Reflection ×1.05, the
  Squirrel Stew perk ×1.02, the Hardcore variants, and two ×1.05 entries conditioned on one global,
  `GetGlobalValue` 0x145867 > 0, one of them `PerkMagLiveNLove08`, the wiki's companion bonus) and Idiot Savant's
  three ranks, whose entries test `HasMagicEffect` (214) on their own marker effect being absent, Intelligence and
  `GetRandomPercent`: rank 1 (×3) authors `GetRandomPercent <= 11 - Intelligence` for Intelligence 1 to 10 and
  `<= 0.5` above it, and stands down once rank 2 (×5, the same table) is owned (`HasPerk` == 0). Fallout 4 reads
  condition 214 from the actor's active effects (`condition::catalog::has_magic_effect_is_native_in`; xEdit authors
  it as `HasMagicEffect` with a base-effect parameter in `wbDefinitionsFO4.pas`), so the entries apply at the rates
  they author, which `vanilla_fo4_experience_perks_compose_as_their_descriptions_say` measures over 20 000 seeded
  draws (11 % at Intelligence 1, 2 % at 10, 1 % above: the draw is an integer in [0, 99], so `<= t` holds for
  t + 1 of 100). No code path of the engine applies the marker effect (`PerkIdiotSavantXPBoostEffect`, 0x1F6B03),
  so it gates an entry off only where something else puts it on the actor. Skyrim authors 214 the same way
  (`wbDefinitionsTES5.pas`; the CK's *HasMagicEffect* page: 1 while a spell that can apply the effect affects the
  actor) and reads the active effects too. Its consumers in `Skyrim.esm` are 11 INFOs, one spell effect and five
  perk-entry condition lists (`TGNightingaleShadowPerk`, `PlayerWerewolfFeed`), whose hook has no composer yet;
  `vanilla_skyrim_has_magic_effect_condition_follows_the_active_effect` reads the first perk's parsed condition.
  Oblivion authors it with an `MGEF` FormID parameter (`wbDefinitionsTES4.pas`) and is read the same way; no vanilla
  Oblivion record (the master and its DLC plugins) tests it, so
  `oblivion_has_magic_effect_condition_sees_a_spells_effect` follows a real spell's effect to the condition. Unsourced:
  the order of the perk entries against the Intelligence factor and the rounding (every vanilla entry multiplies, so
  only the rounding is a choice), how Idiot Savant rank 3 reaches ×5 (its ten entries multiply by 1.0 and bind
  fragments), and the one rank 3 entry whose conditions sit on tab 1 (it multiplies by 1.0 and stays Subject-gated).
  The temporary bonuses reach the player only by a sleep, a seat or a meal that adds the perk, which the engine
  does not do yet; a perk added by another route (a script's `AddPerk`) composes. `levelup perk` honours the Playable
  byte (PERK-GATE-003), which is 0 in Well Rested's `DATA` and 1 in Idiot Savant's.

### 5.5 Quest and Ability bodies (`PERK-BODY`)

- **PERK-BODY-001.** While an actor holds a perk at the rank an Ability entry
  is authored for, the entry's spell MUST be in the actor's spell list
  (`magic::add_spell`, which applies a constant spell's value changes), and
  MUST be removed when the perk is removed ("Spells and Abilities added in
  this way will be removed when the Perk is removed", CK *Perk*). Shipped
  in #6654 (R5). The rank rule is sourced on
  FO3/FNV ("If a specific perk entry is applicable at multiple ranks, it must
  be specified multiple times, once for each rank", GECK *Perk Entry*) and on
  FO4 ("If an entry is applicable at multiple ranks, it must be specified for
  each rank", FO4 CK *Perk*). The Skyrim CK marks entry Rank "Not used";
  `perk_body_census` (2026-11-08) finds every `Skyrim.esm` Ability entry
  authored at rank 0 and no Ability perk with `num_ranks` above 1, so the
  shared rule and the CK agree on every vanilla perk (§3.5).
- **PERK-BODY-002.** After a save and reload, a perk-granted ability spell MUST
  be in `SpellList` exactly once, with its value changes counted once in the
  reloaded `ActorValues` (both columns are saved at HEAD,
  `byroredux/src/save_io/registry.rs`). One round-trip test MUST assert both.
  The mechanism (derived from `Perks` or stored like `AddSpell`) is §10 Q7.
- **PERK-BODY-003.** When an actor gains a perk with a Quest entry, the quest
  MUST be started and set to the entry's stage through the canonical quest
  lifecycle ("A Quest Perk Entry will start a specified quest and set it to a
  specified stage", CK *Perk*).
  Shipped in #6654 (R6). None of CK *Perk*, GECK *Perk Entry* or FO4 CK *Perk*
  says whether it fires once at acquisition or at every rank: `perk_body_census`
  finds one entry per rank (`IntenseTraining` authors ranks 0–9 with stages
  101–110 of one quest), so it fires on acquiring the entry's rank (§3.5).
  Whether the entry's tabs gate it is unobservable, since no vanilla Quest entry
  has a condition tab; they are honoured, fail-closed. **Phase 0: verify** the
  tab question from an extender source that applies the entry (xNVSE or SKSE
  perk-entry visitors).
- **PERK-BODY-004.** Perks granted from `NPC_` (`PRKR`, stamped by
  `npc_spawn/stamps.rs`; xEdit declares `PRKR` in the TES5 and FO4 `NPC_`
  definitions and in neither FO3's nor FNV's, and the parser gates it off
  there) MUST receive their Ability entries the same way as the player's.

### 5.6 Taking a perk (`PERK-GATE`)

- **PERK-GATE-001.** `levelup perk` MUST refuse a perk whose record-level
  conditions (PERK-DEC-001) fail on the player, naming the failing condition
  function. CK: "Sets the conditions necessary to make this perk available";
  FO4 CK: "When conditions are met this perk may be available during level up".
  Shipped in #6654 (R8). On the FO3/FNV level-up menu the conditions are
  evaluated with the skill points allocated in the same level-up
  (`plan_take_perk_with_skill_increases`); **Phase 0: verify** that the original
  menu does so, from a documented description of the level-up order or an
  in-game count with a perk whose skill requirement the same level-up meets.
- **PERK-GATE-002.** `levelup perk` MUST refuse a perk whose `DATA` level
  exceeds the player's level (FO4 CK: "The minimum player level where this
  perk becomes available"). On Skyrim the CK marks Level "Not applicable",
  and all 375 `Skyrim.esm` perks author 0 there (`perk_body_census`,
  2026-11-08), so the check applies to Skyrim without changing a vanilla perk.
  Shipped in #6654.
- **PERK-GATE-003.** `levelup perk` MUST refuse a perk whose `DATA` playable
  flag is clear (CK: playable "identifies … that the perk can be chosen by the
  player when leveling up"). Shipped in #6654.
- **PERK-GATE-004.** Where a perk authors `NNAM`, taking the next rank MUST
  grant the `NNAM` perk rather than raising the held perk's rank. The
  Skyrim CK marks Num Ranks "Not applicable" and entry Rank "Not used"; the FO4
  CK documents both Num Ranks and Next Perk. `perk_body_census` (2026-11-08)
  finds each record of a chain carrying the total at its rank, so the next rank
  replaces the held record; Skyrim's chains end at a record with no `NNAM` and
  Fallout 4's are rings (§3.5). Shipped in #6654.
- **PERK-GATE-005.** Script and console grants (`AddPerk`, `Effect::ChangePerk`)
  MUST NOT be gated: the record's conditions are "Level-Up Menu Conditions"
  (FO4 CK *Perk*), and neither GECK *AddPerk* nor CK *AddPerk - Actor*
  describes a check. `Effect::ChangePerk` checks nothing, which this
  ID keeps.

### 5.7 Observability (`PERK-DX`)

- **PERK-DX-001.** A console command `perk.compose <hook> <base> [entity]` MUST
  print the composed value and, per applied entry, the perk, the operation and
  the running value (`compose_entry_point_traced`). Shipped in #6654 (R10).
- **PERK-DX-002.** A console command `perk.hooks [state]` MUST print the hook
  catalog for the loaded dialect, one line per hook with its state. Shipped in
  #6654.
- **PERK-DX-003.** `perk.compose` MUST also list each held entry on the hook
  that did not apply, with its class (§3.2) and, for Unmodelled, the condition
  function index. Shipped in #6654 (`perk_compose_prints_applied_and_skipped_entries`).
- **PERK-DX-004.** At load-order install, the engine MUST log one line naming
  the loaded dialect with the counts of entries composed, entries on
  non-Consumed hooks by state, and entries skipped for an undecoded shape.
  Shipped in #6654 (the install summary in `perk_entry_points.rs`).
- **PERK-DX-005.** On save load, a held perk whose FormID has no `PERK` record
  in the load order MUST be reported once and contribute nothing. Shipped
  in #6654 (`first_unknown_perk_report`, `perk_entry_points/bodies.rs`); the
  perk already contributed nothing, `compose_entry_point_traced` skipping a
  FormID with no table row. (The GECK records that Fallout 3
  before 1.5 crashed loading such a save, GECK *Perk Entry*, CAUTION.)
- **PERK-DX-006.** `SpellList` MUST be registered for the debug server's
  `inspect` command, so a perk-granted ability is visible on the actor. Shipped
  in #6654: `crates/debug-server/src/registration.rs` registers `SpellList`.

---

## 6. Deliberate deviations and risks

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | The original evaluates every perk condition ("The conditions under which the Perk is effective", CK *Perk*) | A condition the evaluator does not model keeps the entry from firing (PERK-SUB-004) | — | A perk silently weaker than authored → reported per entry (PERK-DX-003) and counted (§8 fireability) |
| 2 | The weapon tab runs on "the weapon being used (if any)" (GECK *Entry Point*) | Runs on a subject that answers weapon-form conditions (PERK-SUB-002/003) | — | Per-instance conditions (mods, condition) answer Unmodelled, not guessed → PERK-SUB-003 |
| 3 | Skyrim *Mod Attack Damage* (35) and *Calculate Weapon Damage* (0) order is not documented | 35 then 0, as shipped (scripting.md) | — | None for vanilla (all multiplicative there); a mod mixing Set and Multiply across them could differ → visible in PERK-DX-001 |
| 4 | Fallout 3 before 1.5 crashed on a save holding a perk from a removed plugin (GECK *Perk Entry*) | The perk is reported and contributes nothing (PERK-DX-005) | Advice never to uninstall a perk mod mid-game | The `Perks` entry stays in the save; re-adding the plugin restores it, which is intended |
| 5 | FO3 *Calculate To Hit Chance* (8) "Broken as of 1.1.0035 patch" (GECK *Entry Point*) | Per §10 Q6 | Any mod that works around the broken hook | A perk that did nothing in the shipped game starts working → Q6 records it as a built-in fix entry or keeps it Inert; the VATS PRD's VATS-PERK-003 shows the result |
| 6 | Ability spells live in the actor's spell list ("the Ability is added to the player's 'spell list'", GECK *Perk Entry*) | Derived from `Perks` and reconciled, if §10 Q7 takes its recommendation (PERK-BODY-002) | — | A script that `RemoveSpell`s a perk's ability sees it return on the next perk change → **Phase 0: verify** whether any vanilla script removes a perk-granted ability |
| 7 | *Add Range To Value* adds `Random(X, Y)`, which the CK *Perk Entry Point* links to *RandomFloat - Utility* ("between the minimum and maximum values (inclusive)"); the distribution is not documented (**Phase 0: verify** by sampling the composed value of a test perk on a Consumed hook in the original game) | Draws uniformly from the seeded `StoryManagerRng` | — | A distribution that differs from the original's shifts averages, not ranges → visible in PERK-DX-001 |
| 8 | Level-up availability enforced by the menu ("Level-Up Menu Conditions: When conditions are met this perk may be available during level up", FO4 CK *Perk*) | Enforced by the gate plan that the FO3/FNV level-up menu and `levelup perk` both call (PERK-GATE) | — | None; script grants stay ungated (PERK-GATE-005) |
| 9 | The activate choice appears in "the popup menu" (CK *Perk Fragments*) | Appears on an engine-native surface until M48's menus, per §10 Q5 | — | It does not look like the original's; the label and what picking it runs are the authored ones (PERK-HOOK-007, PERK-HOOK-012) |
| 10 | xEdit declares a Quest entry's `Quest Stage` as `itU16` (FO3, FNV, TES5 and FO4 definitions) | Read as one byte on FO3, FNV and Skyrim, 16 bits on FO4 and later, as the vanilla data carries it (PERK-DEC-003, §3.5, #6784) | — | A mod authoring a stage above 255 on FO3, FNV or Skyrim reads its low byte; no vanilla entry does → the per-game rule is the parser's, tested in `parse_perk_skyrim_quest_stage_is_u8_with_unused_tail` |

---

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

Waves follow the engine tiers in
[game-compatibility.md](../engine/game-compatibility.md#per-game-support-detail)
and the dialects that exist at HEAD.

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | n/a | No `PERK` record (PERK-NG-001) |
| Fallout 3 | yes | Wave 1. `Fallout3NV` dialect, hooks 0–36; Tier 1 engine support |
| Fallout: New Vegas | yes | Wave 1. Reference title; the shipped hooks were derived on it |
| Skyrim (LE / SE / AE) | yes | Wave 1. `Skyrim` dialect; one xEdit `PERK` definition serves LE and SE (no SSE branch in `wbDefinitionsTES5.pas`'s `PERK`), so LE is counted with SE |
| Fallout 4 | yes | Wave 2. Needs the decode (PERK-DEC-006/007) and the dialect (PERK-DIA-001) first |
| Fallout 76 | no | PERK-NG-006 |
| Starfield | decode only | PERK-DEC-009 keeps the record honest; the runtime waits on the CHARAL Starfield ruleset ([charal.md §8](../engine/charal.md#8-rollout-order), item 8) and §10 Q3 |

### 7.2 Acceptance

Data: the vanilla masters of each in-scope game, installed locally and read
from the directories `crates/plugin/src/esm/test_paths.rs` resolves
(`FO3_ENV`, `FNV_ENV`, `SKYRIM_SE_ENV`, `FO4_ENV`, `STARFIELD_ENV`; the
Skyrim LE master, which has no variable there, is passed to the census by
path). No game file is checked in. The scenarios:

1. **Decode census.** `cargo run --release -p byroredux-plugin --example
   perk_entry_census -- <ESM>` reports `mismatches: 0` on `Fallout3.esm`,
   `FalloutNV.esm`, `Skyrim.esm` (SE and LE) and `Fallout4.esm`, and on
   `Starfield.esm` reports its undecoded entries apart from mismatches
   (PERK-DEC-010). Each run's per-hook entry counts are the input to the hook
   catalog.
2. **Unit composition.** `cargo test -p byroredux-scripting perk_entry_points`
   passes, including the existing `only_the_current_ranks_entry_applies`,
   `condition_tabs_run_on_their_own_subject` and
   `an_unmodelled_condition_keeps_the_entry_from_firing`, and new tests named
   `fo4_dialect_composes_avif_mult`, `weapon_tab_subject_answers_weapon_form`
   and `ability_entry_spell_follows_the_perk`.
3. **Parse.** `cargo test -p byroredux-plugin parse_perk` passes, including new
   `parse_perk_keeps_record_conditions`, `parse_perk_quest_stage_is_u16`,
   `parse_perk_reads_next_perk`, `parse_perk_fo4_epfd_shapes`,
   `parse_perk_skyrim_fragments_key_on_epf3` and the per-game Quest stage tests
   `parse_perk_skyrim_quest_stage_is_u8_with_unused_tail` and
   `parse_perk_fo3nv_quest_stage_is_u8_with_fill_tail` (PERK-DEC-003).
4. **Real-data composition.** The ignored
   `vanilla_fnv_perks_compose_as_their_descriptions_say` and
   `vanilla_fnv_damage_threshold_perks_compose` (`crates/scripting/tests/perk_entry_points_real_data.rs`)
   pass with `FalloutNV.esm`, and a new weapon-tab leg composes
   `DemolitionExpert` on an explosive weapon. New Skyrim and FO4 siblings in the
   same file pass with their masters.
5. **Hook catalog.** The PERK-HOOK-001 test passes, and `perk.hooks` on a
   `--bench-hold` FNV session lists no hook authored by `FalloutNV.esm` as
   Pending at the end of Phase 3.
6. **Live, new script `perk-entry-points.sh`** (written in Phase 2, indexed in
   [docs/smoke-tests/README.md](../smoke-tests/README.md)): FNV Goodsprings,
   `levelup xp` to the first perk level, `levelup perk` on a perk whose
   record conditions fail (refused, failing function named), then on Swift
   Learner (accepted), then `perk.compose 9 100 player` shows the Swift Learner
   entry applied. A Skyrim leg takes a perk with an Ability entry and
   `inspect` on the player shows the spell in `SpellList` once, before and
   after F5 / F9 (PERK-DX-006).
7. **Existing gates stay green.** `m43-tempering.sh` (Skyrim hook 76) and
   `vats-targeting.sh` (extended in Phase 3 with a Concentrated Fire leg: the
   second queued shot at one limb shows the bonus).
8. **Activate entries** (Phase 3, FO4 leg in Phase 4). A new unit test
   `activate_choice_runs_its_entry` in `perk_entry_points` passes, and an
   activate leg of `perk-entry-points.sh` on FNV takes a perk the Phase 0
   census lists on hook 27, activates a reference its tabs accept, sees one
   extra choice with the entry's `EPF2` label on §10 Q5's surface, and picks
   it; the log shows the embedded script ran (PERK-HOOK-007, PERK-HOOK-012).

---

## 8. Metrics

The numbers live in ROADMAP's [M24.2 row](../../ROADMAP.md#tier-6--engine-infrastructure)
until the PRD ships, then in the compatibility matrix's *Verified content*
column ([ROADMAP](../../ROADMAP.md#compatibility-matrix)). Decode mismatches and body coverage are
published there since Phases 1 and 2 closed; hook coverage, fireability and classification wait on
Phases 0, 3 and 4.

| Metric | Definition | Granularity |
|---|---|---|
| Decode mismatches | census shape mismatches | per master |
| Hook coverage | vanilla entry-point entries on Consumed hooks ÷ vanilla entry-point entries on non-Inert hooks | per game |
| Fireability | entries on Consumed hooks that are Fireable at their call site ÷ entries on Consumed hooks | per game |
| Classification | hooks with a vanilla entry and a state other than Pending ÷ hooks with a vanilla entry | per dialect |
| Body coverage | body types with a consumer ÷ body types authored | per game |

---

## 9. Delivery sequence

Phases are ordered by what unblocks the most authored entries on the
reference title. Phases 1 and 2 depend only on HEAD. Phase 3's VATS legs
compose at the VATS scan that exists at HEAD (`concentrated_shot` in
`byroredux/src/systems/vats.rs`); the repeat-count grouping waits on the VATS
PRD's VATS-PERK-001 verify item, and that PRD's Phase 5 consumes the results.
Phase 4 needs no other milestone: the CHARAL FO4 ruleset and the
`CharacterRulesProfile::FALLOUT4` row exist at HEAD
([charal.md §8](../engine/charal.md#8-rollout-order), item 3, struck as
shipped; `crates/core/src/character/profile.rs`), and only this PRD's
PERK-DEC-006/007 and PERK-DIA-001 stand before it.

**Phase 0 — Census and catalog (no engine code).** Run the census on every
master in §7.2 scenario 1 and draft the hook catalog from its output, each
authored hook with a state and a source. Close the **Phase 0: verify** items.
*Status 2026-11-20: open (#6651).* The Phase 2 to 4 censuses answered the verify
items that Skyrim's Ability rank rule, Quest entry timing, Skyrim's level byte,
`NNAM` against `num_ranks`, the FO4 weapon-damage hook and hook 56's Target tab
named (§3.5). The catalog draft is unfinished: `perk.hooks pending` lists the rows still
`Pending { id: UNCLASSIFIED }` (271 of 324 at HEAD on 2026-11-22). What is left:

| Item | Requirement |
|---|---|
| Skyrim fragment index ↔ `EPF3` index (the `Skyrim.esm` census) | PERK-DEC-011 |
| FO4 priority case (an in-game count; the data shows only that the case exists) | PERK-DIA-004 |
| Per-hook tab subjects: FO4 hooks other than 14 and 35 | PERK-SUB-001 |
| FO4 *Run Immediately* timing | PERK-HOOK-007 |
| Whether a Quest entry's tabs gate it (an extender source) | PERK-BODY-003 |
| Whether the level-up menu evaluates perk conditions with that level-up's skill points | PERK-GATE-001 |
| Scripted removal of perk abilities | §6 row 6 |
| *Add Range To Value* distribution | §6 row 7 |
| FO3/FNV hook 8: what "Broken as of 1.1.0035" means, and a community fix | §10 Q6 |

Write the Ability-grant subsection of scripting.md (Related; not written at
HEAD). Exit: the catalog classifies every hook a vanilla master authors, and the
verify items above are closed or filed as issues.

**Phase 1 — Decode residue.** PERK-DEC-001 to -012. Exit: §7.2 scenarios 1
and 3 pass on every master scenario 1 names. *Status: shipped, #6652 closed 2026-11-07.*

**Phase 2 — Bodies, gates and observability.** PERK-BODY, PERK-GATE,
PERK-DX, PERK-HOOK-001/002/011. Exit: §7.2 scenarios 2 and 6 pass; the
catalog test passes. *Status: shipped, #6654 closed 2026-11-08.*

**Phase 3 — Subjects and the FO3/FNV/Skyrim hooks.** PERK-DIA-002/003,
PERK-SUB, PERK-HOOK-003 to -009 and -012. The activate legs need §10 Q5's
surface; on its recommendation that is the `MessageBox` page, which exists at
HEAD. Exit: §7.2 scenarios 4, 5, 7 and 8 pass; hook coverage and
fireability published for FO3, FNV and Skyrim. *Status: shipped, #6657 closed 2026-12-28.* Shipped: PERK-DIA-002/-003, PERK-SUB-001 (FO3/FNV, Skyrim), -002 and -003, PERK-HOOK-004 and -006, the repeat-shot half of PERK-HOOK-003, hooks 39 and 40 of PERK-HOOK-005 (`db042e899`), the activate entries of PERK-HOOK-007/-012 for FO3/FNV and Skyrim (unit test `activate_choice_runs_its_entry`), the live legs of §7.2 scenarios 7 (Concentrated Fire in `vats-targeting.sh`) and 8 (`perk-entry-points.sh activate`, which runs `m65-robotics-expert.sh`), PERK-HOOK-014's seven hooks with a calculation, and the coverage numbers in ROADMAP's M24.2 row. No `FalloutNV.esm` hook is Pending. Not built, and not part of the exit: PERK-HOOK-005's hook 3 (SHOULD), PERK-HOOK-009 (SHOULD, #8153), and the unclassified Skyrim, FO4 and unauthored rows.

**Phase 4 — Fallout 4.** PERK-DIA-001/004/005, PERK-HOOK-008/010 and the FO4
legs of PERK-HOOK-007/012. Exit: the FO4 siblings of scenarios 4 and 8 pass;
FO4 hook coverage published. *Status 2026-11-20: in progress (#6659).* Shipped: the `Fallout4` dialect (PERK-DIA-001), the fragment report on composition (PERK-HOOK-008) and the weapon-damage and carry-weight hooks (PERK-HOOK-010). Open: FO4's activate leg (PERK-HOOK-007/-012), the FO4 priority verify and FO4 coverage.

---

## 10. Decisions required

Each needs the project owner. The recommendation is the first option.

1. **Q1 — Scope: decode plus consumer, or decode only.** ROADMAP's M24.2 row
   names decode work only. Recommended: decode and runtime together, as this
   document does, because a decode without a reader is the anti-pattern
   ROADMAP tracks and most of M24.2's listed decode already shipped (§3.3 D2,
   D3); the ROADMAP row is rewritten to point here. Alternative: keep M24.2
   decode-only (PERK-DEC) and file the runtime under M47.2, where the composer
   lives; consequence: M47.2 is listed as completed (2026-10-12) in ROADMAP's
   Completed Milestones, so it would have to be reopened or a new milestone
   created; until then the decoded fields stay unread and Phase 0's catalog
   has no milestone to land in.
   **Decided** (2026-11-03): the recommendation — decode and runtime
   together, as this document does; ROADMAP's M24.2 row is rewritten to
   point here.
2. **Q2 — FO4 composition order, if Phase 0 finds no observable case.**
   Recommended: follow the FO4 CK text (lower number takes precedence, so the
   lower number applies last) as a property of the FO4 dialect (PERK-DIA-004);
   consequence: FO4 composes in descending priority, the reverse of FO3/FNV
   and Skyrim, and the order key becomes a dialect property. Alternative: one
   ascending order for every dialect; consequence: simpler, and wrong for FO4
   mods that rely on the documented direction.
   **Decided** (2026-11-03): the recommendation — if Phase 0 finds no
   observable case, FO4 follows the FO4 CK text (lower number applies last)
   as a property of the FO4 dialect (PERK-DIA-004).
3. **Q3 — Starfield.** Recommended: decode correctness of the `DATA` fields
   now (PERK-DEC-009), and Starfield's `EPFD` shapes, `PRRK` rank blocks and
   runtime when the CHARAL Starfield ruleset is buildable (charal.md §8, item
   8, still open); the census reports Starfield's entries as undecoded until
   then (PERK-DEC-010). Alternative: mark Starfield out of this PRD entirely;
   consequence: `PerkRecord` keeps reporting Starfield's trait, rank, playable
   and hidden fields from the wrong bytes until someone notices.
   **Decided** (2026-11-03): the recommendation — Starfield gets `DATA`
   decode correctness now (PERK-DEC-009); its `EPFD` shapes, `PRRK` rank
   blocks and runtime wait for the CHARAL Starfield ruleset, and the census
   reports its entries as undecoded until then (PERK-DEC-010).
4. **Q4 — The weapon subject.** Recommended: a scratch subject entity, created
   once at boot and lent the attacker's equipped weapon's base form for the
   length of one composition, as `TemperingSubject` is lent the item being
   tempered (`crates/scripting/src/tempering.rs`); consequence: conditions on
   the weapon's base form answer (the GECK *Entry Point*'s example is an
   `IsEnergyWeapon` check), per-instance ones (mods, condition) stay
   Unmodelled (PERK-SUB-003), and no two compositions may lend the same
   scratch entity at once. Alternative: make equipped weapons real entities;
   consequence: per-instance conditions become answerable, at the cost of an
   inventory and equip model change far outside this PRD.
   **Decided** (2026-11-03): the recommendation — a scratch subject entity
   created once at boot and lent the attacker's equipped weapon's base form
   for one composition, as `TemperingSubject` is lent the item being
   tempered.
5. **Q5 — Where the activate choice appears.** The CK *Perk Entry Point* (and
   the FO4 CK's entry-point template) adds the choice "in addition to the
   normal activation prompt", both CKs' *Perk Fragments* pages call it "the
   popup menu", and the GECK *Entry Point* says it "Presents a choice list".
   Recommended: the engine-native `MessageBox` page (`GameMenuPage`, surface
   S3 in the [Game UI Integration PRD](game-ui-integration.md)), which exists
   at HEAD and shows a title, text and authored buttons (`MessageBoxView`,
   `crates/debug-ui/src/panels/`): activating a reference with at least one
   passing choice opens it with the default action and one button per `EPF2`
   label, until M48's menus replace it; consequence: one surface for every
   game, drivable headless, at the price of an extra page where Skyrim and FO4
   show the choice on the prompt. Alternative A: an extra key on the native
   HUD's activation prompt (`draw_hud`), as the Skyrim CK describes;
   consequence: closer to Skyrim and FO4, but it needs a second activate
   binding, and `InteractionPrompt` must carry an authored label where today
   it holds only a compile-time verb. Alternative B: no choice surface; only
   Run Immediately entries fire, and FO4's fragments stay reachable through
   `perk.run`; consequence: FO3/FNV and Skyrim activate perks, and FO4's
   non-immediate ones, remain unusable in play.
   **Decided** (2026-11-03): the recommendation — the activate choice
   appears on the engine-native `MessageBox` page (surface S3) until M48's
   menus replace it.
6. **Q6 — FO3 *Calculate To Hit Chance* (8), broken in the shipped game.**
   The GECK says "Broken as of 1.1.0035 patch" and nothing more, so **Phase
   0: verify** what "broken" means (never runs, or runs with a wrong value)
   and whether FNV, which shares the `Fallout3NV` dialect, runs it, from a
   community fix that addresses it (the UFO3P / FOSE sources
   [builtin-fixes.md §3](../engine/builtin-fixes.md#3-fix-catalog) lists) and
   the census's vanilla hook-8 entries. Recommended: compose it on both games,
   and record it as an *engine behaviour* fix entry
   ([builtin-fixes.md §2](../engine/builtin-fixes.md#2-kinds-of-fix): "ordinary
   correct code plus a catalog entry and test"), in the fix-record shape of
   [§4](../engine/builtin-fixes.md#4-fix-record): a stable namespaced `id`
   that is never reused, `games` FO3 with the rules profile split, `kind
   engine`, `source` the GECK note plus whatever fix the verify item finds
   (FIX-003: no source, no fix), `test` the composition test (FIX-008), and
   listed in the fix report (FIX-009). Being composed, the hook needs no
   per-game branch (FIX-004), and LMC-NG-009's default of no bug-for-bug
   reproduction holds. The built-in fix catalog is PROPOSED with no entries
   built, so the hook catalog row cites the entry until that catalog exists; if
   no community fix is found, the entry is class `intent`, whose default is
   builtin-fixes.md's own open question
   ([§8](../engine/builtin-fixes.md#8-open-questions), item 2). Consequence:
   a hook-8 perk that did nothing in the shipped FO3 changes the VATS chance
   in Redux, and the fix report says so. The VATS PRD's VATS-PERK-003 shows
   the composed chance either way. Alternative: catalogue
   it Inert on FO3 only, matching the shipped game; consequence: a perk the
   GECK author meant to work never does, and the hook catalog must split the
   shared `Fallout3NV` row by rules profile.
   **Decided** (2026-11-03): the recommendation — compose FO3 *Calculate To
   Hit Chance* (8) on both games, recorded as an engine-behaviour fix entry
   in the builtin-fixes catalog.
7. **Q7 — How a perk's ability spell is held** (PERK-BODY-002). At HEAD
   `SpellList` is saved, and so is `ActorValues`, which already holds the
   value changes a constant spell made (`byroredux/src/save_io/registry.rs`);
   `magic::add_spell` and `remove_spell` are idempotent (a spell already
   present is neither added nor applied again); the actor's racial spells are
   the derived precedent (`RaceSpells`, re-derived at spawn and not saved,
   `crates/scripting/src/magic.rs`). Recommended: derived from `Perks`, by a
   reconcile through `add_spell` / `remove_spell` whenever `Perks` changes or
   a save loads, so the spell follows the perk on every path that adds or
   removes it, and a reload finds the spell already in the saved list and
   applies nothing twice; consequence: one reconcile pass per `Perks` change,
   and a spell that both a perk and a script's `AddSpell` granted leaves with
   the perk, because `SpellList` does not record who added a spell.
   Alternative: write it into the saved `SpellList` once at acquisition, like
   `AddSpell`; consequence: no reconcile pass, but a path that removes a perk
   and forgets the spell leaves it on the actor, and the CK's "removed when the
   Perk is removed" (CK *Perk*) then depends on every such path.
   **Decided** (2026-11-03): the recommendation — a perk's ability spell is
   derived from `Perks` by a reconcile through `add_spell` / `remove_spell`
   on every `Perks` change and save load.

---

## 11. Document map

| Need | Go to |
|---|---|
| How the composer works, the shipped hooks, priority and rank rules | [scripting.md § Perk entry points](../engine/scripting.md#perk-entry-points-m472) |
| FO4 perk fragments and `perk.run` | [scripting.md § Perk fragments](../engine/scripting.md#perk-fragments-m472) |
| Which condition functions are modelled | [scripting.md § Condition evaluator](../engine/scripting.md#condition-evaluator-m471) |
| `Perks`, the dialect row, perk gates in CHARAL | [charal.md](../engine/charal.md), [§7](../engine/charal.md#7-what-stays-out-of-scope), [§8](../engine/charal.md#8-rollout-order) |
| VATS model and Concentrated Fire | [charal-fnv-fo3-ruleset.md § VATS](../engine/charal-fnv-fo3-ruleset.md#vats-tuning-action-points-regen-and-the-radiation-gauge--built-6350) |
| FO4 perk chart | [charal-fo4-ruleset.md § Perk chart](../engine/charal-fo4-ruleset.md#perk-chart--complete-7--7-special-columns-70-perks) |
| `PERK` and the records tier | [esm-records.md](../engine/esm-records.md) |
| Tempering and crafting perks | [story-manager.md § 6.4](../engine/story-manager.md#64-producer-inventory-what-can-fire-today) |
| Engine tiers per game | [game-compatibility.md](../engine/game-compatibility.md#per-game-support-detail) |
| Smoke-test index | [docs/smoke-tests/README.md](../smoke-tests/README.md) |
| Bug-for-bug policy and the extender API | [legacy-mod-compatibility.md](legacy-mod-compatibility.md) |
| Built-in fix rules and the fix record (§10 Q6) | [builtin-fixes.md](../engine/builtin-fixes.md) |
| VATS values the perk hooks modify (`VATS-PERK`) | [vats.md](vats.md) |
| Native pages and menu surfaces (§10 Q5) | [game-ui-integration.md](game-ui-integration.md) |
| Live milestone state and published metrics | [ROADMAP.md](../../ROADMAP.md) |

---

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-11-01 | First draft | — |
| 2 | 2026-11-01 | Review round 1 folded in: FO3 tab subjects from xEdit's FO3 `wbPERKEntryPoints`, FO4 `EPFT` 8, Starfield hook range 0–254, `wbPERKFunctionNames`, CK Num Ranks wording, FO4 CK rank rule, Phase 3/4 dependencies (CHARAL FO4 row shipped), Q6 on builtin-fixes §2/§4 and FIX-003/004/008/009, Q1 split into Q7, Related owners for both bodies, VATS PRD rev 2 cross-references (PERK-HOOK-003/005, VATS-PERK-001/004/005/006), §6 rows 2 and 7 sourced | claude: revise |
| 3 | 2026-11-03 | Review round 2 folded in: §3.3 re-read at HEAD (DT target tab unsupplied, `embedded_script_at`, Skyrim fragments D13); Skyrim perk fragments PERK-DEC-011 and the activate run path PERK-HOOK-012; `EPF2` split out as PERK-DEC-012; Skyrim "Not Used" hooks Inert PERK-HOOK-011; activate entries player-only and FO4 Run Immediately verify; PERK-DEC-008 and FO3/FNV ability-rank verify items closed from xEdit and GECK *Perk Entry*; DT target subject and hook-56 verify; census rule consistent with Starfield decode-only; HEAD states on DEC-010, DX-004, DX-005; §6 rows 1, 6, 7, 8 sourced, row 9 added, row 6 pointed at Q7; Phase 0 verify list as a table; Q1 (M47.2 closed), Q3, Q4 (shared scratch entity), Q5 (`MessageBox` page, sources), Q7 (saved `ActorValues`, idempotent `add_spell`) | claude: revise |
| 4 | 2026-11-03 | Owner decisions Q1–Q7 recorded, every one the recommendation; ROADMAP's M24.2 row now points here (Q1) | owner: approved |
| 5 | 2026-11-03 | → ACTIVE: parent #6635 and phase issues #6651, #6652, #6654, #6657, #6659 filed; the Phase 0 verify items are acceptance criteria of #6651 | — |
| 6 | 2026-11-05 | PERK-SUB-002 shipped ahead of Phases 0-2 at the owner's request, for the FNV perks that had no effect: hook 56's Target tab settled from the census, `IsWeaponSkillType` modeled from the newly decoded `DNAM` skill, R4 and §3.2 updated | claude: revise |
| 7 | 2026-11-20 | Review round 3 folded in: §3.3 re-read at HEAD after Phases 1 and 2 shipped (D4, D5, D8, D10, R2, R5, R6, R8, R10 and the matching "Today" sentences), each phase's state recorded in §9 and the Tracking line, the Phase 0 verify tags the Phase 2–4 censuses closed rewritten as sourced facts (PERK-BODY-001/-003, PERK-GATE-002/-004, PERK-HOOK-010) with the measured answers moved to §3.5 and the Phase 0 table cut to the open items, PERK-DEC-003 stated per game with §6 row 10. The log had no rows for the 2026-11-06 to 2026-11-09 edits | claude: revise |
| 8 | 2026-11-22 | Review round 4 folded in: the unclassified-hook count read from `perk.hooks pending` (271 of 324, not 272) in §3.3 and §9; §8 says which metrics are published and which wait on open phases, and the M24.2 row publishes decode mismatches (0 on five masters, #6652) and body coverage (3 of 3 on four games, `perk_body_census` 2026-11-22); D12 names its test; the status line trimmed | claude: revise |
| 9 | 2026-12-09 | Review round 5 folded in: FNV hooks 39/40 consumed (`db042e899`) and their verify settled by the VATS design (PERK-HOOK-005, §9); the FO3/FNV level-up menu calls the gate plan (PERK-NG-003, §6 row 8, R8); draft-skill evaluation marked Phase 0: verify (PERK-GATE-001); hook 35's subjects supplied (PERK-HOOK-004); unwritten live legs of scenarios 7 and 8 named in Phase 3; shipped tags on DX-002/-003, GATE-003, HOOK-001/-002/-004/-006/-011 | claude: revise |
| 10 | 2026-12-09 | Owner approved revision 9: the review round 5 corrections as folded in | owner: approved |
| 11 | 2026-12-15 | Owner asked for the Fallout 4 XP perk hooks (a community table of the XP modifiers, each row checked against `Fallout4.esm`): PERK-HOOK-013 added; *Mod Exp* (22) Consumed by the experience system and `ExperienceGain` mapped to it on Fallout 4, which also makes FO3 / FNV *Adjust Experience Points* apply to a script's grant as the GECK says it does ("any experience"); hooks 82, 120 and 121 classified Pending under it; Idiot Savant recorded as a gap on condition 214. No other requirement changed | claude: revise |
| 12 | 2026-12-15 | Owner asked for condition 214 (`HasMagicEffect`) on Fallout 4: it reads the actor's active effects there, so Idiot Savant's *Mod Exp* entries apply at the rates they author; PERK-HOOK-013's "declared gap" sentence replaced by the measured rates. No other requirement changed | claude: revise |
| 13 | 2026-12-15 | Owner asked for condition 214 (`HasMagicEffect`) on Skyrim too: it reads the actor's active effects there as on Fallout 4; PERK-HOOK-013's Skyrim sentence now records the consumers in `Skyrim.esm` and the test. No other requirement changed | claude: revise |
| 14 | 2026-12-15 | Owner asked for condition 214 (`HasMagicEffect`) on Oblivion too: it reads the actor's active effects there as on Fallout 4 and Skyrim; PERK-HOOK-013's sentence records that vanilla Oblivion has no consumer and names the test that follows a spell's effect to the condition. No other requirement changed | claude: revise |
| 15 | 2026-12-28 | #6657: PERK-SUB-001 names UESP's table as Skyrim's tab-subject source (the verify item is closed for Skyrim); §3.5 records the tab-count and weapon-tab measurements; §9 Phase 3's status brought to the tree. No requirement's behaviour changed | claude: revise |
| 16 | 2026-12-28 | Owner approved revisions 11 to 15 | owner: approved |
| 17 | 2026-12-28 | Owner took the #6657 proposal of 2026-12-15 (one requirement covering the unowned FNV hooks, a Blocked row per hook citing an issue): PERK-HOOK-014 added, 29 hooks Blocked on #8139 to #8150. A check of each hook's calculation found eight the engine already has, which the proposal did not expect; those stay Pending rather than be catalogued Blocked | claude: revise |
| 18 | 2026-12-28 | Owner approved revision 17 | owner: approved |
| 19 | 2026-12-28 | #6657: PERK-HOOK-014's hooks 2, 4, 25, 42, 43, 44 and 55 composed, each with what it does not cover. Hook 12 moved to Blocked (#8151): revision 17 described it as consumable restoration, and the GECK runs it on the natural healing rate, which the engine does not have | claude: revise |
| 20 | 2026-12-28 | Owner approved revision 19 | owner: approved |
| 21 | 2026-12-28 | #6657: the companion perception hooks 69, 70 and 71 added to PERK-HOOK-014's Blocked list (#8152); PERK-HOOK-009's unbuilt rows filed as #8153; Phase 3 recorded shipped, with §7.2 scenario 8's live leg run from `perk-entry-points.sh` | claude: revise |
| 22 | 2026-12-28 | Owner approved revision 21 | owner: approved |
| 23 | 2026-12-29 | #8144: PERK-HOOK-014's hooks 20 (*Ignore Locked Terminal*, Computer Whiz) and 32 (*Ignore Broken Lock*, Infiltrator) composed over the Fallout 3 / New Vegas terminal-lockout and lock-breaking mechanics; the `TERM` DNAM hack-difficulty decode and the 0/25/50/75/100 Science and Lockpick gates are recorded in `charal-fnv-fo3-ruleset.md` | claude: revise |
| 24 | 2026-12-29 | #8145: PERK-HOOK-014's hook 23 (*Modify Addiction Chance*, ChemResistant) composed over the FO3 / FNV chem-addiction mechanic: `ALCH` ENIT's withdrawal spell decoded, the GECK *Addiction Formula* (authored chance or UMON usage monitor against `fAddictionUsageMonitorThreshold`, then hook 23) rolled on consumption, a hit adding the withdrawal `SpellType::Addiction` spell and counting `Times Addicted`; the formula and its limits are recorded in `charal-fnv-fo3-ruleset.md` | claude: revise |
| 25 | 2026-12-29 | #8140: PERK-HOOK-014's unarmed special-move hooks composed over the FO3 / FNV unarmed attacks — directional power attacks (61, 62, 65, 66), the standard counter after a blocked melee/unarmed hit (64), and the V.A.T.S. Paralyzing Palm strike (29) with its default `PerkParalyzingPalm` spell and the modelled Paralysis archetype; `HitEvent::power_attack` is set for the directional moves; the mechanic and its limits are recorded in `charal-fnv-fo3-ruleset.md` and `vats.md` | claude: revise |
| 26 | 2026-12-30 | #8146: PERK-HOOK-014's hook 11 (*Adjust Book Skill Points*, Comprehension) composed over FO3 / FNV skill-book reading: `BOOK.DATA` byte 1 maps to the taught skill's AVIF and base one point, `inv.use` raises the skill permanently at the 100 cap and consumes the book; skill books are usable in the inventory UI; recorded in `charal-fnv-fo3-ruleset.md` | claude: revise |
| 27 | 2026-12-30 | #8147: PERK-HOOK-014's hooks 48 (*Has Jury Rigging*) and 68 (*Modify Item Damage*) composed over FO3 / FNV item condition: weapon per-shot and armor per-hit wear use `fDamageToWeaponValue` scaled by authored health and hook 68 (Maintenance/Built to Destroy), field repair is gated by hook 48 and follows the GECK *Item Repair Formula* consuming a similar donor; `charal-fnv-fo3-ruleset.md` records the mechanic and limits | claude: revise |
| 28 | 2026-12-30 | #8148: PERK-HOOK-014's hook 57 (*Modify Chance for Ammo Item*, Hand Loader / Vigilant Recycler) composed over FO3 / FNV ammunition case recovery: `AMMO.DAT2` consumed percentage and casing form decoded, a player's shot rolls the composed chance (clamped 0–100, weapon on tab 1) with `StoryManagerRng` and adds the casing; recorded in `charal-fnv-fo3-ruleset.md` | claude: revise |
| 29 | 2026-12-30 | #8141: PERK-HOOK-014's hooks 28 (*Mysterious Stranger*), 41 (*Miss Fortune*), 46 (*Has Meltdown*) and 67 (*VATS HelperChance*) composed over FO3 / FNV V.A.T.S. sequence end and Energy Weapon kills: the helper roll uses `fVATSStrangerOdds` composed through hook 67, queues the helper weapon's authored damage and counts its misc stat; Meltdown detonates `DOBJ` slot 24 (`MinePlasmaExplosion`) with the mine blast falloff; `charal-fnv-fo3-ruleset.md` and `vats.md` record the mechanics and limits | claude: revise |
| 30 | 2026-12-30 | #8142: PERK-HOOK-014's hooks 34 (*Calculate Gun Spread*), 37 (*Reload Speed*), 38 (*Equip Speed*), 53 (*Modify Weapon Strength Req*) and 54 (*Modify Aiming Move Speed*) composed over FNV weapon handling: the player gun-spread formula and deterministic shot cone, the `DNAM` Reload Time / Strength Requirement decode, aim state, reload and equip timing, and CTDA 108 `GetWeaponAnimType`; recorded in `charal-fnv-fo3-ruleset.md` | claude: revise |
| 31 | 2026-12-30 | #8143: PERK-HOOK-014's hooks 59 (*Modify Throwing Velocity*) and 72 (*Adjust Explosion Radius*) composed over FO3 / FNV thrown weapons and projectile explosions: the player's throw of ammo-less Grenade Throw / Thrown weapons, `PROJ` projectile explosion on impact or fuse with `PendingTrapHits` blast falloff, and the player explosion-radius scaling; recorded in `charal-fnv-fo3-ruleset.md` | claude: revise |
| 32 | 2026-12-30 | #8139: PERK-HOOK-014's hooks 1 (*Calculate My Critical Hit Chance*), 36 (*Modify Enemy Critical Hit Chance*) and 52 (*Knockdown Chance*) composed over the FO3 / FNV critical-hit and on-hit knockdown rolls: the GECK critical-chance formula with `CRDT` weapon multiplier and condition, hook 1 / hook 36, VATS bonus and per-round V.A.T.S. criticals, critical damage through hook 2, and the `IsWeaponInList` (399) condition over `SuperSlam`'s knockdown chance queueing `PushActorRequest`; recorded in `charal-fnv-fo3-ruleset.md` | claude: revise |
| 33 | 2026-12-30 | #8156 composed PERK-HOOK-014 hook 47 over the targeted Health feed | codex: revise |
