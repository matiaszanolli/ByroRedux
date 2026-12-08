# Audit Suite Summary — --preset comprehensive — 2026-12-07

**Code audited**: `325a9f05f` (frozen snapshot).

> **1 CRITICAL: ECS-D1-01.** The `IsEssential()` fragment guard reads `QuestStageState`
> while `apply_effects` holds it for write, which panics, in release builds too
> (`crates/scripting/src/fragment/effects/guards.rs:127`). The code path was confirmed by
> reading it. Whether any shipped or mod script reaches it is unknown.
> Report: [AUDIT_ECS_2026-12-07.md](AUDIT_ECS_2026-12-07.md).

| Audit | Findings | CRITICAL | HIGH | MEDIUM | LOW | Report |
|---|---|---|---|---|---|---|
| ECS | 3 | 1 | 1 | 0 | 1 | [report](AUDIT_ECS_2026-12-07.md) |
| Scripting | 5 | 0 | 4 | 1 | 0 | [report](AUDIT_SCRIPTING_2026-12-07.md) |
| Papyrus | 6 | 0 | 3 | 1 | 2 | [report](AUDIT_PAPYRUS_2026-12-07.md) |
| Runtime | 17 | 0 | 2 | 5 | 10 | [report](AUDIT_RUNTIME_2026-12-07.md) |
| Exterior | 3 | 0 | 2 | 0 | 1 | [report](AUDIT_EXTERIOR_2026-12-07.md) |
| Oblivion | 7 | 0 | 1 | 5 | 1 | [report](AUDIT_OBLIVION_2026-12-07.md) |
| FNV | 5 | 0 | 1 | 3 | 1 | [report](AUDIT_FNV_2026-12-07.md) |
| UI | 5 | 0 | 1 | 2 | 2 | [report](AUDIT_UI_2026-12-07.md) |
| Character | 5 | 0 | 1 | 1 | 3 | [report](AUDIT_CHARACTER_2026-12-07.md) |
| Save | 4 | 0 | 1 | 2 | 1 | [report](AUDIT_SAVE_2026-12-07.md) |
| NIFAL | 3 | 0 | 1 | 1 | 1 | [report](AUDIT_NIFAL_2026-12-07.md) |
| Physics | 3 | 0 | 1 | 1 | 1 | [report](AUDIT_PHYSICS_2026-12-07.md) |
| Audio | 3 | 0 | 1 | 1 | 1 | [report](AUDIT_AUDIO_2026-12-07.md) |
| AI | 6 | 0 | 1 | 0 | 5 | [report](AUDIT_AI_2026-12-07.md) |
| Starfield | 4 | 0 | 1 | 0 | 3 | [report](AUDIT_STARFIELD_2026-12-07.md) |
| Renderer | 3 | 0 | 1 | 0 | 2 | [report](AUDIT_RENDERER_2026-12-07.md) |
| Skyrim | 2 | 0 | 1 | 0 | 1 | [report](AUDIT_SKYRIM_2026-12-07.md) |
| ESM | 5 | 0 | 0 | 1 | 4 | [report](AUDIT_ESM_2026-12-07.md) |
| SpeedTree | 5 | 0 | 0 | 1 | 4 | [report](AUDIT_SPEEDTREE_2026-12-07.md) |
| Parsers | 4 | 0 | 0 | 2 | 2 | [report](AUDIT_PARSERS_2026-12-07.md) |
| Performance | 3 | 0 | 0 | 2 | 1 | [report](AUDIT_PERFORMANCE_2026-12-07.md) |
| FO3 | 3 | 0 | 0 | 2 | 1 | [report](AUDIT_FO3_2026-12-07.md) |
| Mods | 3 | 0 | 0 | 1 | 2 | [report](AUDIT_MODS_2026-12-07.md) |
| FO4 | 2 | 0 | 0 | 2 | 0 | [report](AUDIT_FO4_2026-12-07.md) |
| Gameplay | 2 | 0 | 0 | 1 | 1 | [report](AUDIT_GAMEPLAY_2026-12-07.md) |
| Tech debt | 17 | 0 | 0 | 0 | 17 | [report](AUDIT_TECH_DEBT_2026-12-07.md) |
| NIF | 2 | 0 | 0 | 0 | 2 | [report](AUDIT_NIF_2026-12-07.md) |
| Concurrency | 1 | 0 | 0 | 0 | 1 | [report](AUDIT_CONCURRENCY_2026-12-07.md) |
| Safety | 1 | 0 | 0 | 0 | 1 | [report](AUDIT_SAFETY_2026-12-07.md) |
| Tooling | 1 | 0 | 0 | 0 | 1 | [report](AUDIT_TOOLING_2026-12-07.md) |
| Regression | 0 | 0 | 0 | 0 | 0 | [report](AUDIT_REGRESSION_2026-12-07.md) |

Total: **133 findings** (1 critical, 24 high, 35 medium, 73 low). Unchanged-since-baseline
dimensions skimmed: renderer 11; nif 2, 3; nifal 4, 5, 6; gameplay 3; tooling "Tool CLIs";
starfield 5.

## HIGH findings

**Saves, quests and lost state**
- RT-1: after a load that does not cover every resident actor, saving is refused (FO3/FNV). Reproduced.
- RT-2: a New Vegas new game stalls at VCG01 stage 80. Reproduced 4 of 4, headless only.
- SAVE-2026-12-07-D5-01: loading before any cell empties the inventory.
- SCR-2026-12-07-D2-01: quest reset-on-start erases script variables (vanilla Skyrim).
- SK-D3-2026-12-07-01: script writes to disabled actors are lost, or break loadout and saves.

**Gameplay and AI**
- CHAR-2026-12-07-D4-01: FO3/FNV player skills stay at 15 whatever chargen picked.
- FNV-2026-12-07-01: an actor's death item is never given to the corpse (also Skyrim, FO4, Oblivion).
- AI-2026-12-07-D4-01: killing an innocent with several blows is no longer murder (from the #7678 fix).
- PHYS-2026-12-07-01: NPC shields stay where the actor first stood (Skyrim, Oblivion).
- OBL-D2-2026-12-07-01: leveled-creature placements spawn nothing (8,005 placements).

**Rendering, audio and content**
- REN-2026-12-07-D2-01: a black GI path counts as untraced, adding full sky to occluded exteriors (code reading only).
- NIFAL-2026-12-07-01: a "window/jar/glass" name plus alpha test turns solid walls into glass.
- EXT-D5-2026-12-07-01: water wave crests scramble far from the origin.
- EXT-D4-2026-12-07-01: the wind direction byte is read as degrees (low practical urgency).
- AUD-2026-12-07-01: Skyrim `Sound.Play` is mostly silent (the SOUN to SNDR link is not followed).
- SF-2026-12-07-D4-01: clothed Starfield humans lose their hands.

**Scripts and untrusted input**
- ECS-D1-02: lock order in `SpeechTarget::bind`.
- PEX-2026-12-07-D3-01: later assignments are dropped after an else-merge.
- PEX-2026-12-07-D3-02: `v = a && b` folds wrongly (no vanilla script affected today).
- PEX-2026-12-07-D2-01: a crafted `.pex` allocates gigabytes.
- SCR-2026-12-07-D7-01: JsonUtil accepts an unbounded array.
- SCR-2026-12-07-D7-02: JContainers recursion can overflow the stack.
- SCR-2026-12-07-D6-01: the schematic reader has no nesting cap.
- UI-D4-2026-12-07-01: fontconfig font libraries are uncapped.

## How far to trust this

- Apart from the runtime audit, most findings come from reading code and data and were
  not reproduced in a running engine.
- Performance dimensions 2, 3, 4, 6 and 8 got light coverage (1,830 commits since baseline).
- FNV dimensions 3 and 4 ran their real-data lanes only.
- Regression re-checked 40 fixes older than the 2026-10-31 baseline (27 pass, 13 partial,
  0 fail). The roughly 970 fixed since then were not re-verified one by one.
- Runtime did not run the `--full`-only gates or Starfield telemetry, had no audio device,
  and ran under Xvfb, so its frame rates compare with nothing.

## Before publishing

- Some findings overlap or reach further than their report: PERF-D5-01 and REN-D2-02 are
  related but distinct; FNV-2026-12-07-02 also reaches Skyrim and FO4; FO3-D5-001 and
  FO3-D5-002 reach FNV and Oblivion.
- Runtime logs and captures are in `/tmp/audit/byro-1207/runtime/`, which does not survive
  a reboot.

## Publish

```
/audit-publish docs/audits/AUDIT_<TYPE>_2026-12-07.md
```

for every report above except Regression.
