# Investigation — Issue #6651 (M24.2 Phase 0: perk census, hook catalog draft & verify items)

**Domain:** `esm-plugin`/`scripting`/`character` — **no engine code** (data + documentation task).
**Phase 0** of PRD `docs/prd/perk-entry-points.md`; parent #6635. Phases 1-3 shipped (#6652, #6654, #6657 closed); Phase 4 (#6659) in progress.

## A1 baseline — census on every master (§7.2 scenario 1)

Built `perk_entry_census` (release) and ran it on all six vanilla masters. Every file is checked in under `docs/engine/perk-census/`.

| Master | PERK | entry-point entries | mismatches | undecoded | fragments matched |
|---|---:|---:|---:|---:|---:|
| Fallout3.esm (FO3NV) | 87 | 42 | 0 | — | n/a |
| FalloutNV.esm (FO3NV, reference) | 176 | 143 | 0 | — | n/a |
| Skyrim.esm SE | 375 | 449 | 0 | — | 9/9 EPF3 index ✅ (PERK-DEC-011) |
| Skyrim.esm LE (Wine prefix) | 375 | 449 | 0 | — | 9/9 EPF3 index ✅ |
| Fallout4.esm (FO4) | 538 | 701 | 0 | — | 34/34 EPFB index ✅ (PERK-DEC-011) |
| Starfield.esm | 502 | 1915 | 0 | 1906 | 25/25 EPFB index ✅ (PERK-DEC-011; PRRK/EPFD undecoded per §10 Q3) |

`mismatches: 0` on every master → PERK-DEC-010 / PERK-G-002 satisfied.

## Verify-item status

**Closed with census evidence:**

- **PERK-DEC-011** — Skyrim fragment index == one activate entry's EPF3 index: 9/9 (SE and LE). FO4 EPFB match: 34/34. Starfield EPFB match: 25/25.
- **PERK-DIA-004** — FO4 priority case: observable case EXISTS. `census_fo4.txt` reports `ORDER-SENSITIVE` on hooks 4, 11, 35, 36, 58 (+18, 29, 30, 91, 123); hook 35 carries Set Value entries at priorities 0–95. So Q2's decided direction (FO4 CK, descending priority / lower number applies last) applies as a FO4-dialect property. No in-game count can determine which entry wins; that stays the original engine's behaviour.
- **PERK-BODY-001** — Skyrim Ability rank rule: every Skyrim.esm Ability entry authored at rank 0, no `num_ranks` > 1; shared rule agrees with CK on every vanilla perk.
- **PERK-BODY-003** — Quest entry fires on acquiring the entry's rank (one entry per rank; e.g. IntenseTraining ranks 0–9, stages 101–110). No vanilla Quest entry has condition tabs → tab gating unobservable; tabs honoured fail-closed.
- **PERK-GATE-002** — all 375 Skyrim.esm perks author DATA level 0 → level check applies to Skyrim without changing a vanilla perk.
- **PERK-GATE-004** — NNAM vs num_ranks: chain records each carry the total at their rank; Skyrim chains end at a record with no NNAM; FO4 chains are rings (72 of 79 bounded by "already held").
- **PERK-HOOK-010** — FO4 outgoing weapon-damage hook = 35 *Mod Weapon Attack Damage* (154 entries, every weapon-class perk); hook 93 *Mod Typed Weapon Attack Damage* holds 4 damage-type-scoped entries, waits on a damage-type model.
- **PERK-SUB-002** — hook 56's Target tab = the attacker (Settled in issue #6651 comment, rev 6, implemented in a290c755f). `CENSUS_ENTRY_POINT=56` on FalloutNV.esm lists Stonewall and Hit the Deck, both `IsWeaponSkillType` — reads as the incoming attack only if Target is the attacker.
- **PERK-HOOK-005** — hooks 39 *Action Point Regen* (multiplies AP regen rate) and 40 *Action Point Cost* (cost of one queued attack) shipped in `db042e899` (PRD rev 9); the vanilla entries and perk descriptions settle rate vs. multiplier.
- **FNV hook 27 (Activate) perks** — Cannibal, MisterSandman, CannibalChallengePerk, RoboticsExpert, GhastlyScavenger; all `fn 9` Add Activate Choice, `None` data, tabs [0,1].
- **FO4 hook 14 Run Immediately** — `TutorialDrinkWater` and `CIS_PlayerActivateEventSender_Perk` have `run_immediately=true`; the other 18 entries `false`. (PERK-HOOK-007 timing — see "open" below.)

**Still open — to be filed as separate issues (Phase 0 exit: "closed or filed as issues"):**

- **PERK-SUB-001** — per-hook tab subjects for FO4 hooks other than 14 and 35 (FO4 CK entry-point pages + `CENSUS_ENTRY_POINT=<n>`).
- **PERK-HOOK-007** — FO4 *Run Immediately* timing ("in addition to the default activation" vs "every frame conditions are met"); needs what the vanilla Run Immediately fragments do with `akTargetRef` or an in-game run count.
- **PERK-GATE-001** — whether the FO3/FNV level-up menu evaluates perk conditions with that level-up's allocated skill points (documented description of level-up order, or in-game count).
- **§6 row 6** — whether any vanilla script `RemoveSpell`s a perk-granted ability (xNVSE/SKSE perk-entry visitors or a vanilla quest whose stage only a perk entry sets).
- **§6 row 7** — *Add Range To Value* distribution (sample composed value of a test perk on a Consumed hook in the original game); engine draws uniformly from `StoryManagerRng`.
- **§10 Q6** — FO3/FNV hook 8 "Broken as of 1.1.0035": never runs or runs with a wrong value; whether FNV runs it; community fix sources (builtin-fixes.md §3) and the census's vanilla hook-8 entries (all multipliers: Gunslinger/Commando/Sniper ×1.25, Fast Shot ×0.8, Trigger Discipline ×1.2, MS08RewardPerk ×1.1, identical on both games).

## Code state

- `crates/scripting/src/perk_entry_points/catalog.rs` — all 324 hook rows (FO3NV 0–73, Skyrim 0–91, FO4 0–157) classified Consumed/Pending/Blocked/Inert with subjects. Catalog test suite: 12/12 pass (`cargo test -p byroredux-scripting --lib perk_entry_points::tests::catalog`).
- `docs/engine/scripting.md` — added the Ability-grant subsection (PERK-BODY-001/-002, Q7: spell derived from `Perks` via `add_spell`/`remove_spell` reconcile on every `Perks` change and save load).
- No engine code changed. No cross-crate surface touched.
