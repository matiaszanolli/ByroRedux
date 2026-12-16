# #6657: M24.2 Phase 3: condition subjects and the FO3/FNV/Skyrim hooks

Labels: enhancement, gameplay, scripting, combat, inventory, game:fnv, game:fo3, game:skyrim, ui, character

State: OPEN · filed 2026-11-03 · last updated 2026-11-11

Part of #6635. PRD [§9 Phase 3](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/perk-entry-points.md#9-delivery-sequence). Depends on Phase 2 (hook catalog, `perk.compose`, `perk-entry-points.sh`) and Phase 1 (`EPF2` / `EPF3`, the FO3/FNV embedded script and the Skyrim fragments the activate path runs), and on Phase 0's PERK-SUB-001/-002, PERK-HOOK-005 and §10 Q6 answers. Wave 1: Fallout 3, New Vegas, Skyrim.

Other milestones: the VATS legs compose at the VATS scan that exists at HEAD (`concentrated_shot` in `byroredux/src/systems/vats.rs`); the repeat-count grouping waits on the VATS PRD's VATS-PERK-001 verify item, and that PRD's Phase 5 consumes the results (#6350; related #6422). The activate choice uses the Game UI Integration PRD's surface S3 (M48), the `MessageBox` page that exists at HEAD (Q5). Q4 (scratch weapon subject) and Q6 (hook 8) apply.

PERK-HOOK-008 sits inside §9 Phase 3's "PERK-HOOK-003 to -009" range but is FO4-only and named again in Phase 4; it is tracked in the Phase 4 issue. The FO4 legs of PERK-HOOK-006/-007/-012 and the FO4 rows of PERK-SUB-001 need the `Fallout4` dialect and are likewise Phase 4's.

## Acceptance Criteria
- [ ] PERK-DIA-002: no consumer outside `perk_entry_points` names a per-dialect hook index; it names the calculation and the dialect maps it in one table per dialect (the `BarterModel::perk_hooks` shape); `combat.rs` stops passing `fnv::ADJUST_EXPERIENCE_POINTS` / `fnv::ADJUST_GAINED_SKILL_POINTS`
- [ ] PERK-DIA-003: the value-function set is a property of the dialect (FO3/FNV 1–7; Skyrim and FO4 1–7 and 12–14); `resolve_op` no longer gates 12–14 on `Skyrim` alone
- [ ] PERK-SUB-001: each Consumed FO3/FNV and Skyrim hook's catalog row lists the subject of every tab above 0 (FO3/FNV from xEdit `wbPERKEntryPoints`; Skyrim from Phase 0's verify answer)
- [ ] PERK-SUB-002: on the weapon-damage and Damage Threshold hooks the attacker's equipped weapon is supplied as the weapon tab's subject, and on FNV hooks 56 and 58 the target tab's subject too (hook 56's actor per Phase 0), through Q4's scratch subject lent the weapon's base form for one composition (`weapon_tab_subject_answers_weapon_form`, A2)
- [ ] PERK-SUB-003: the weapon subject answers the weapon-form conditions Phase 0 listed; a condition on per-instance weapon state is Unmodelled, never a guessed value
- [ ] PERK-SUB-004: Unmodelled conditions still keep an entry from firing (`tabs_pass`; `an_unmodelled_condition_keeps_the_entry_from_firing`, A2)
- [ ] PERK-HOOK-003: FO3/FNV *Has Concentrated Fire* (33) composed from 0 when VATS opens; when non-zero the VATS scan passes the queued shot's repeat count as `concentrated_shot` instead of 1 (same-target-part grouping per VATS-PERK-001) (A7)
- [ ] PERK-HOOK-004: FO3/FNV *Player Kill AP Reward* (35) composes the AP restored when a VATS sequence ends with at least one kill, from a base of 0; its weapon-conditioned entries use PERK-SUB-002's weapon subject
- [ ] PERK-HOOK-005 (SHOULD): FNV *Action Point Regen* (39) and *Action Point Cost* (40) compose the AP regeneration and the VATS AP cost the VATS PRD consumes (VATS-PERK-004/-005), with the value Phase 0 settled; *Calculate Weapon Attack AP Cost* (3) catalogued on its own row
- [ ] PERK-HOOK-006: *Add Leveled List On Death* (FO3/FNV 21, Skyrim 9) adds the entry's leveled list to the victim's inventory when the perk owner kills it, without running the inventory-add script events
- [ ] PERK-HOOK-007 (FO3/FNV 27, Skyrim 14): *Add Activate Choice* offers one extra choice labelled by `EPF2` when the player activates a reference whose tabs pass, on the `MessageBox` page (Q5); *Run Immediately* runs without a choice; *Replace Default* suppresses the default activation; only the player's activations run these entries (`activate_choice_runs_its_entry`, A8)
- [ ] PERK-HOOK-009 (SHOULD): Skyrim's spell-applying hooks (*Apply Combat Hit Spell*, *Apply Bashing Spell*, *Apply Sneaking Spell*, …) cast the entry's spell on the subject the CK names when the triggering event happens, through `magic_effects::cast_spell`; each is its own catalog row, one not built is Pending with this ID
- [ ] PERK-HOOK-012 (FO3/FNV, Skyrim): picking an activate choice, or a *Run Immediately* entry firing, runs what the entry carries: on Skyrim the fragment its `EPF3` index binds (PERK-DEC-011), reported through `report_perk_entry`, and the `EPFT` 4 spell cast on the activated reference; on FO3/FNV the embedded script (PERK-DEC-008) (A8)
- [ ] §10 Q6 applied: FO3/FNV *Calculate To Hit Chance* (8) composed on both games, recorded as an engine-behaviour fix entry (stable id, `games` FO3, `kind engine`, `source` from Phase 0's verify, `test` the composition test) that its catalog row cites
- [ ] A4: the ignored `vanilla_fnv_perks_compose_as_their_descriptions_say` and `vanilla_fnv_damage_threshold_perks_compose` (`crates/scripting/tests/perk_entry_points_real_data.rs`) pass with `FalloutNV.esm`; a new weapon-tab leg composes `DemolitionExpert` on an explosive weapon; the new Skyrim sibling passes with `Skyrim.esm`
- [ ] A5: the PERK-HOOK-001 test passes, and `perk.hooks` on a `--bench-hold` FNV session lists no hook authored by `FalloutNV.esm` as Pending
- [ ] A7: `m43-tempering.sh` (Skyrim hook 76) and `vats-targeting.sh` stay green; `vats-targeting.sh` gains a Concentrated Fire leg (the second queued shot at one limb shows the bonus)
- [ ] A8: `activate_choice_runs_its_entry` passes; the activate leg of `perk-entry-points.sh` on FNV takes a hook-27 perk from the Phase 0 list, activates a reference its tabs accept, sees one extra choice with the entry's `EPF2` label on the `MessageBox` page, picks it, and the log shows the embedded script ran
- [ ] Hook coverage and fireability (§8) published in ROADMAP for FO3, FNV and Skyrim

**Exit:** §7.2 scenarios 4, 5, 7 and 8 pass; hook coverage and fireability published for FO3, FNV and Skyrim.


## Progress log (owner comments on the issue)

### 2026-11-05

**PERK-SUB-002 delivered ahead of the phase order, in a290c755f**, at the owner's request. This issue stays open for the rest of Phase 3.

- **Done:** PERK-SUB-002 on the weapon-damage and Damage Threshold hooks, through Q4's scratch subject. `weapon_tab_subject_answers_weapon_form` passes. PERK-SUB-004's `an_unmodelled_condition_keeps_the_entry_from_firing` still passes.
- **A4, partly:** `vanilla_fnv_weapon_conditioned_perks_compose` is new and passes on `FalloutNV.esm`, including the weapon-tab leg for `DemolitionExpert`. The Skyrim sibling is not written.
- **PERK-SUB-003, partly:** the weapon subject answers what the census finds on weapon tabs: `IsWeaponSkillType` and `IsInList` on FNV hooks 0, 56 and 58, `IsInList` on FO3 hook 0, and `GetIsID` and `HasKeyword` on Skyrim hooks 0 and 35. Other hooks have not been surveyed.
- **Not done:** PERK-SUB-001's catalog rows, because the catalog is Phase 2's. Every other hook's weapon tab, such as *Player Kill AP Reward* under PERK-HOOK-004.
- **Still Unmodelled, so they do not fire:** Unstoppable Force (`GetWeaponAnimType`, `GetAnimAction`) and Purifier (`GetIsCreatureType`).

**Inference to check:** a bare-handed actor lends `Fists` (`0x1F4`, skill 45 Unarmed in both Fallout masters). That comes from the record and from perk descriptions naming "Unarmed attacks"; no source states that the original does this.


### 2026-11-08

Progress (commits ae8c3310d, bb74efca2, 9e88a183b), issue left open:

**Done**
- PERK-DIA-002: PerkCalculation names what a perk modifies and maps it to a hook per dialect in one table; combat.rs, tempering.rs, encumbrance, VATS name the calculation (a source scan holds it). PERK-DIA-003: the value-function set is PerkEntryPointDialect::has_value_function (1-7 both, 12-14 Skyrim).
- PERK-HOOK-006: Add Leveled List On Death (FO3/FNV 21, Skyrim 9) puts its list, expanded at the victim's level, straight into the victim's inventory (no OnAdd). Catalog row Consumed.
- PERK-HOOK-004: Player Kill AP Reward (35): vats_confirm records the sequence's targets and vats_sequence_end_system restores the hook-35 composition (base 0, weapon + slain target tabs) once the funnel has resolved the hits. Catalog row Consumed.
- PERK-SUB-002 and PERK-SUB-004 were already in (a290c755f); HOOK-003's repeat pricing (#6422) too.

**Still open**: PERK-SUB-001 for Skyrim (tab subjects unsourced), -003; PERK-HOOK-003's queued-repeat-count pass, -005 (AP regen/cost 39/40 need the Phase 0 settle), -007 / -012 (activate choice on the MessageBox page and what it runs, A8), -009 (Skyrim spell hooks), the Q6 to-hit hook (8), A4 (real-data legs), A5 (no FNV hook with a vanilla entry left Pending — most are still under the explicit UNCLASSIFIED id), A7 (vats-targeting.sh Concentrated Fire leg) and the ROADMAP coverage table. Exit does not hold yet.

### 2026-11-09

Progress in 15d11fcd0, issue left open (exit not met).

**Done**
- Q6: FO3/FNV *Calculate To Hit Chance* (8) composes onto every VATS part's chance in `vats_scan`, so `vats.status` shows it (VATS-PERK-003). It is held to `fVATSMaxChance` again, and a chance the model zeroed (out of range) stays zero. The hook-8 catalog row is Consumed and cites the engine-behaviour fix id in a comment, since the built-in fix catalog does not exist yet. Tests: `vats_hit_chance_composes_the_to_hit_perks`, `the_to_hit_perks_scale_the_scanned_chance_and_stay_under_the_cap`, and `vanilla_fnv_to_hit_perks_compose` on `FalloutNV.esm`.
- A4, Skyrim sibling: `vanilla_skyrim_weapon_conditioned_perks_compose` passes on `Skyrim.esm` (`Armsman40`, weapon-keyword tab).
- PERK-HOOK-003: the repeat count already lives at queue time (#6422), because the scan cannot know which shot of a part a queue holds. The PRD now records that reading; nothing further to build short of the A7 smoke leg.
- The vanilla hook-8 entries are all multipliers and identical on FO3 and FNV (Gunslinger, Commando, Sniper x1.25, Fast Shot x0.8, Trigger Discipline x1.2, MS08RewardPerk x1.1).

**Not sourced**
- What "Broken as of 1.1.0035" means, and the community fix that addresses it, are still unfound. The fix entry cites the GECK note alone.
- Whether the original caps the chance after the perk is not sourced; the cap is a recorded assumption.

**Still open**
- PERK-SUB-001 for Skyrim (tab subjects unsourced) and PERK-SUB-003's other hooks.
- PERK-HOOK-005 (39 / 40; needs the Phase 0 settle), -007 / -012 (activate choice and what it runs, A8), -009 (Skyrim spell hooks).
- A5 (hooks the FNV master authors still sit under UNCLASSIFIED), A7 (vats-targeting.sh Concentrated Fire leg, needs a Vulkan session), and the ROADMAP coverage table.

### 2026-11-11

Progress in 683d9a92b, issue left open (exit not met).

**Done**
- PERK-HOOK-007 (FO3/FNV 27, Skyrim 14): an *Add Activate Choice* entry is held as a perk body, and `compose_activate_choices` returns the player's entries whose tabs pass, with the activated reference as tab 1. Sources for the Target tab: xEdit FNV `epcTarget`, and UESP *Skyrim Mod:Mod File Format/PERK* ("Perk Owner (0) and Target (1)") for Skyrim; both catalog rows are Consumed (`byroredux/src/perk_activate.rs::compose_player_activation`).
- §10 Q5: a passing choice holds the player's activation on the native message-box page. Button 0 is the default activation under the prompt's verb, then one button per `EPF2` label. The answer resolves at the start of `interaction_system`, so a default activation released from `ui.answer` (Late stage) still reaches the Update consumers. `ScriptMessage.source` became `MessageAnswer`, which routes the answer.
- PERK-HOOK-012: a pick runs the FO3/FNV embedded script as a reference script on the activated reference, or reports the Skyrim fragment its `EPF3` index binds (`akTargetRef` = the activated reference) and casts *Apply Spell* on it. *Run Immediately* runs beside the activation, and with *Replace Default* in its place.
- A8 unit legs: `activate_choice_runs_its_entry` in both crates. The scripting one runs vanilla `RoboticsExpert`'s bytecode (`SetUnconscious 1`, `player.RewardXP 10`, `ModPCMiscStat`), and the robot, not the player, ends up unconscious.
- `perk_entry_census` with `CENSUS_ENTRY_POINT=<n>` now prints each activate entry's label, flags, spell and embedded script (source and bytes).

**Inference to check**
- A picked choice, or a Replace Default entry, replaces the whole activation, so the target receives no `OnActivate`. The CK offers the choice "in addition to the normal activation prompt"; no source says whether the original sends `OnActivate` then.

**Found in the data**
- FNV's five hook-27 entries (Cannibal, CannibalChallengePerk, GhastlyScavenger, MisterSandman, RoboticsExpert) and FO3's three all require the player to be sneaking (`IsSneaking` on tab 0). The engine has no sneak stance, and `IsSneaking` answers 0 for everyone, so none of them can fire in play yet. They also gate on `HasBeenEaten` (127), `GetUnconscious` (242), `GetSleeping` (49) and `GetIsCreatureType` (438), which the evaluator does not model. Their scripts need `StartCannibal` (`0x107E`) and `StartMisterSandman` (`0x107C`) on Fallout.
- Skyrim: `VampireFeed` and `DA11Cannibalism` gate on `GetVampireFeed` (226) and `HasSpell` (264), which are unmodelled. `PlayerWerewolfFeed`, `DLC1PlayerWerewolfSavageFeeding` and the Dragonborn `DLC2TTR3aAshExtractionPerk` / `DLC2TTR5BriarheartHarvestPerk` have all their conditions modelled.

**Still open**
- The live A8 leg of `perk-entry-points.sh`, which waits on a sneak stance for FNV.
- PERK-HOOK-005, -009, PERK-SUB-001 (Skyrim) / -003, A5, A7, and the ROADMAP coverage table.
- FO4's activate leg (#6659): its Run Immediately timing is a Phase 0 verify item.


## Commits that reference this issue (git, not the issue)

- `b73899734` (2026-11-11) Refs #6657: GetSleeping, GetUnconscious and GetIsCreatureType answer conditions on FO3 / FNV — no matching issue comment; it removes three of the unmodelled conditions the 2026-11-11 comment lists as blocking the hook-27 entries.

---

Snapshot of the GitHub issue as of 2026-11-11 (last comment); GitHub is authoritative. The issue stays open until the exit holds: §7.2 scenarios 4, 5, 7 and 8 pass and hook coverage and fireability are published for FO3, FNV and Skyrim. Close it only with a commit that says `Fix #6657`; earlier commits use `Refs #6657`.

