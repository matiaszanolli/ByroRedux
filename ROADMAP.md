# ByroRedux — Roadmap

A Rust + Vulkan rebuild of the Gamebryo/Creation engine lineage, targeting the full Oblivion → Starfield range. This document is the live source of truth for **what works, what's next, and why**. Session narratives live in [HISTORY.md](HISTORY.md); per-commit archaeology lives in `git log`; sections retired from this file (superseded bench records, closed known issues, full milestone implementation logs) live verbatim in [`docs/archive/roadmap-history.md`](docs/archive/roadmap-history.md).

**Keeping this document honest.** Run `/session-close` at the end of each working session. It diffs stated facts against ground truth (test count, LOC, open issues, bench freshness, completeness of repro commands) and proposes a single synchronised edit across ROADMAP / HISTORY / README. Ritual-driven, not hook-driven — one checkpoint per session, not N per commit. Live state only: when something closes, it becomes a one-liner under [Completed Milestones](#completed-milestones) or leaves the file.

---

## Status

**Last session close:** Session 128, 2026-12-25. Workspace numbers (tests, LOC,
files, issue dirs) live in [Project Stats](#project-stats) only. CI's lock-order job fails at this close (last green `bbec28bfb`, 2026-12-15).

**Gates.** `rust-toolchain.toml` pins rustc 1.100.0 (#5308; raised from 1.96.0 on 2026-11-14), above the 1.97 MSRV (wasmtime 51). The bench-of-record below (`6805b264b`, 2026-12-01) shows HEAD slower than the
outgoing record `d9a201c71` (946 commits stale at this close) under a same-machine control on four of five scenes: −3% to +19% TAA, +9% to +27% FSR Quality (R6a-regress-24). The older **R6a-regress-22** was the bench camera
moving with `b9e961eeb`'s spawn ladder, not renderer code (#5128); a small residual stays open — the top-of-frame
all-slots fence wait that dominates GPU-bound frames (#5365, the throughput half of closed #4606/#5117).

**What works today.**
- **Content loading.** Interior cells load and render from unmodified game
  data for Oblivion, FO3, FNV, Skyrim SE and FO4, plus a walkable Starfield
  Cydonia interior, all through one `cell_loader`. Exterior grids load with
  LAND terrain and splatting, stream as the player moves (M40), and draw
  distant LOD: `.btr`/`.bto` with a per-game band ladder on Skyrim/FO4, Skyrim
  `.btt` tree LOD (#4913), `_far.nif` placement LOD on Oblivion and the `blocks\` quad LOD on FO3/FNV (M35). FO4 precombines decode from CSG (M49).
- **Parsers.** NIF parses across seven games, 100% recoverable everywhere; the
  [compatibility matrix](#compatibility-matrix) is the single home for rates.
  Archives: BSA v103/v104/v105, BA2 v1/v2/v3/v7/v8. ESM record totals come
  from the floor-based `parse_rate_fnv_esm` test — prefer its output to any
  pinned count.
- **Renderer.** RT-first: ray-query shadows, ReSTIR-DI, RT reflections,
  bounded material-aware path-traced GI, SVGF, TAA and FSR 3.1 (Quality is the
  default). Also: clustered lights, volumetric froxel fog with a transported
  combustion solver, bloom, RT water, EXAL ground cover, and interior
  godrays / sky apertures (a vertical slice,
  [`interior-godrays-status.md`](docs/engine/interior-godrays-status.md)).
  Exposure is auto-metered by default (`a070baaad`), with ACES or AgX. BLAS
  compaction and LRU eviction, TLAS refit, GPU skinning, reversed-Z depth (#6642).
- **Actors.** NPCs spawn with skeleton, body, FaceGen head and outfit (M41).
  Fourteen AI package procedures run by default (locomotion seven + Eat/Sleep +
  Dialogue + graph locomotion + Flee, UseWeapon, UseItemAt and Find; Accompany
  and Ambush ride Follow and Guard), with authored walk clips and
  KCC-backed steps (M42). Faction hostility starts combat on sight and
  disengages after a grace period (#4414, #4816). FNV-era ragdolls run on
  Rapier (M41.x). Actors reach destinations in other cells through load doors, offscreen
  when unwatched, and stay moved across saves ([cross-cell travel](docs/engine/cross-cell-travel.md), #6850).
- **Player.** Rapier kinematic character controller (M28.5), swimming and
  diving (WATAL W1), a visual body with a first/third-person toggle
  (`a070baaad`), and on the P2 fixture a melee → damage → death → loot loop.
  Native HUD vitals and objective text. Native F5/F9 quicksave/quickload
  through the deferred player-save queue, with quest state, cross-cell door
  saves, graceful quit and a validation-clean 30-minute soak all gated
  (P5, 2026-10-01; the soak's restore defect #5155 fixed 2026-10-22). A sneak stance and each game's
  detection formula drive witnesses, sneak attacks and the HUD indicator (M65, [design](docs/engine/sneak-detection.md)).
- **Scripting.** ECS-native event hooks and condition evaluator
  (M47.0/M47.1). Compiled `.pex` is decompiled and lowered through a
  recognizer chain (QUST fragments, aliases, SCEN/PACK scenes; MQ101 plays
  end-to-end), with a bounded Papyrus interpreter for the fragments,
  reference scripts and quest-alias scripts it declines (M47.2). An SCDA interpreter runs Oblivion/FO3/FNV quest
  scripts and the object scripts on placed references (M47.3). A first magic-runtime slice covers spell lists and
  the RACE `SPLO` racial pair (#4415).
  Dialogue: NPC activation selects a topic, a native response surface
  presents the INFO, and its `TIF_` fragments dispatch (P4).
  Story Manager (#5366; M43 closed 2026-10-30): Skyrim+ quests autostart
  from the authored event tree — `SMBN`/`SMEN`/`SMQN` decode, a producer for every
  event on M43's list (`KILL`, `CLOC`, `ADIA` conversations, `CRFT`, FO4's `HACK`, …),
  condition-gated dispatch through the M47.1 evaluator into the canonical quest
  lifecycle, live-gated by [`sm1-story-manager.sh`](docs/smoke-tests/sm1-story-manager.sh).
- **Save/load.** Full-ECS snapshot with validation gates, atomic write and
  live load-apply (M45/M45.1).
- **Audio.** kira spatial audio: footsteps, ambient, per-cell reverb, water routing (M44);
  game music on Oblivion / FO3 / FNV ([music.md](docs/engine/music.md), #6860) and authored Skyrim / FO4 location and battle music; xWMA effects, voices and music decode in process ([PRD](docs/prd/xwma-audio.md), #7411 open).
- **UI.** Ruffle-hosted Scaleform menus with Skyrim (AVM1) and FO4 (AVM2) host
  profiles (R4); MenuXml HUDs for Oblivion/FO3/FNV and the vanilla Skyrim/FO4 `hudmenu.swf` (M48.4–M48.7). The games' installed menus run where the engine feeds them — inventory, containers, barter, rest, loading, pause, level-up, dialogue and the Skyrim console among them; per-game counts are in the matrix's menu column, and the unfed remainder is #7042. `PlayBink` movies play full screen, decoded in
  process: Bink 1 via `mercs2_bink`, Bink 2 and its audio via the clean-room `bink2` / `binkaudio` crates (#6855).

**What doesn't work yet.**
- Redux-native plugin loading: the manifest → `DataStore` →
  `DependencyResolver` layer (`crates/plugin`) has no production caller —
  the live path is `parse_esm_with_load_order` (#5609).
- AI beyond locomotion: CastMagic (no FO3/FNV package uses it), Find's remaining object
  types and UseWeapon's weapon-class types are unbuilt; `pack.ambient` names each decline.
  Pathfinding covers Oblivion (`PGRD`) through FO4 including cross-tile joins
  (#3802; FO4's `NVNM` body since #7797, its cover triangles still undecoded).
- FO76/Starfield actors have no walk-clip source (FO4's run through its Havok
  2014 behavior graphs).
- A restyled dialogue menu (M48): the native page names the speaker, cues who is
  speaking and numbers the replies; the dialogue layers and voice are live
  ([`dialogue-trees.md`](docs/engine/dialogue-trees.md)).
- Starfield CDB materials: `.mat` texture slots merge from the streaming CDB
  index (`224a19372`, `18fce7e43`), and opacity, roughness, metalness and ambient
  occlusion are used (#7421, #7422, #7423, under #7419).
- Texture streaming (M39) is on by default only for BA2 DX10 sources (`render.texture_streaming` =
  Auto). BSA and loose sources wait on Phase 4. FO4's A9 soak passed 2026-12-26 and Starfield's A8
  2026-12-27 ([run record](docs/engine/texture-streaming.md#1210-starfield-a8-7417-2026-12-27)).
- Oblivion's actor values are live (tracking #7007): the engine supplies the 72 `AVIF` records
  `Oblivion.esm` lacks (index coverage 70 / 70 vanilla-resolvable) under its own plugin identity, every
  actor is populated at spawn (`Oblivion.esm` census, 2026-11-17: `NPC_` 2 482 / 2 482 and `CREA` 914 / 914 carry
  all 33 standard values), and saves store portable `FormIdPair` keys (v133). The player's Magicka, Fatigue and Health follow the executable's formula (#7037, #7041). The consumers read
  them (#7011: detection, sneak attacks, HUD bars, constant-effect abilities, starting disposition; live gate
  `docs/smoke-tests/oblivion-actor-values.sh` passes). Open: the auto-calc flag timing (#7022)
  ([`charal-oblivion-ruleset.md`](docs/engine/charal-oblivion-ruleset.md)).

**Active focus.**
- Two approved PRDs are in their early phases: real 3D `.spt` trees ([PRD](docs/prd/speedtree-geometry.md), #7445; generator under construction, [table](#speedtree-trees); trees still draw as one stand-in quad) and, in survey, [character movement](docs/prd/character-movement.md) (#7435).
- The [playable vertical slice](#playable-vertical-slice) is **complete**
  (P0–P5, closed 2026-10-01). Its follow-ons are listed there; none of them
  blocks the slice.
- M-LIGHT (#6595) has closed Phases 0–4. Phase 3 (#6603) closed on 2026-11-20 with A2–A5, A14 and the far-sun gate passing, A11 judged against a re-anchored entry and A13 by the brackets the phase adds ([evidence](docs/audits/MLIGHT_phase3_exit_2026-11-20.md)). Phase 4 (#6604, sky IBL) closed on 2026-11-22 (PRD rev 50): the split-sum sky probe from an exact table, the probe mip above roughness 0.6, traced sky-specular occlusion, the sun counted once, π-scaled light-loop specular and the portal-sky GI escape, with A6 / A17 passing and A9, A11, A12, A13 recorded. Phase 5 (#6599) is next; L4's exit waits on the RCG radiance cache (#7069).
  [Reference Lighting PRD](docs/prd/reference-lighting.md) · [Phase 3 results](docs/audits/MLIGHT_phase3_exit_2026-11-18.md).
- Fire, smoke and explosions (#6531, [plan](docs/engine/fire-volumetrics-plan.md)):
  Phases 1–3 (local grid, integration, species scattering) are built and await review.
- RT lighting and material recovery: R0–R3 are complete. The rest is tracked
  in [`rt-lighting-material-recovery.md`](docs/engine/rt-lighting-material-recovery.md).
- WATAL: W0 and W1 are closed on FNV and Skyrim (2026-10-26); distant water is per
  cell (#5243); the rest is in [`watal.md`](docs/engine/watal.md).

### How to run a bench

**Repro-command CWD note:** bare `--bsa` / `--textures-bsa` / `--materials-ba2` names resolve against CWD, not the `--esm` folder. Run each bench with CWD set to that game's `Data/` directory. Run from elsewhere → archives silently fail → scene loads near-empty (Prospector: 36 entities / 3 meshes / spurious ~1792 FPS).

**CWD-immune alternative (#3346):** `--game <profile>` (`fnv` / `fo3` / `skyrim` / …) expands to *absolute* `--esm` / `--bsa` / `--textures-bsa` paths from `assets/debug_profiles.toml` via `expand_game_profile_args` (`byroredux/src/boot/cli.rs`), so it works from any CWD and cannot mistype an archive name. Prefer it for ad-hoc runs and audits:
`cargo run --release -- --game fnv --cell GSProspectorSaloonInterior --bench-frames 300 --bench-hold`.
The bench-of-record table below deliberately keeps the bare-name + `cd` form for apples-to-apples continuity with the historical record — do not restate those numbers under a different invocation shape.

**Standing methodology.** Every refresh includes a same-machine control (the outgoing record's commit rebuilt in a worktree and benched in the same session), a pinned `--camera-pos` / `--camera-forward`, and an isolated `BYROREDUX_SETTINGS_PATH` (full text: [`roadmap-history.md` §2](docs/archive/roadmap-history.md#2-superseded-bench-records)).

Superseded records (R6a-stale-15 at `8a668eff` through `4c9a5b36`) are in [`roadmap-history.md` §2](docs/archive/roadmap-history.md#2-superseded-bench-records); raw rows for every matrix are in `docs/audits/BENCH_*.tsv`.

### Bench-of-record (LIVE) — stepped-camera refresh (2026-12-01, HEAD `6805b264b`)

Full matrix, 5 scenes × 5 configs × 3 runs of 300 frames, median, 1280×720 output, per-scene CWD set to that game's `Data/`, run on the desktop (an xvfb probe read Cornell at 31.6 FPS, X11 present-bound, so it is not comparable). **75 runs, zero rejections**, every fingerprint gate passing.
Raw rows: `docs/audits/BENCH_stepped-camera_6805b264b.tsv`. Repro: `scripts/fsr-bench-matrix.sh 3 300`, harness `e7d7af3c9` (the previous harness with the scene table moved verbatim into `scripts/bench-scenes.sh`; provenance: `scripts/check-bench-harness-provenance.sh`).

**Same-machine control:** the outgoing record `d9a201c71` rebuilt in a worktree and run scene by scene, alternating with HEAD, under HEAD's harness copied in byte-identically (its TSV header still stamps `994620123`): `docs/audits/CONTROL_stepped-camera_d9a201c71_under-e7d7af3c9.tsv`. Both builds were compiled with rustc 1.100.0 (the control's own pin is older; this keeps the control about the code, not the compiler). Same camera pose on all five scenes; each scene ran both builds back to back, a fresh `BYROREDUX_SETTINGS_PATH` per scene and build.

**Run conditions:** RTX 4070 Ti at 9–26% utilisation before launch, 1-minute load 1.5–3.0 per launch, desktop resident (Firefox, Steam, shell). Not idle. The harness does not pin the ray-quality tier (see below).

| Scene | TAA (native) | FSR Quality | net recovery | FSR Performance |
|---|---:|---:|---:|---:|
| Cornell (39 ent, redistributable control) | **87.9 FPS / 11.38 ms** | 109.9 FPS / 9.10 ms | +2.28 ms (+20%) | 153.1 / 6.53 (+43%) |
| Prospector (4261 ent) | **78.8 FPS / 12.69 ms** | 89.3 FPS / 11.20 ms | +1.49 ms (+12%) | 128.0 / 7.82 (+38%) |
| Whiterun BanneredMare (6675 ent) | **67.6 FPS / 14.80 ms** | 117.6 FPS / 8.51 ms | +6.29 ms (+43%) | 164.7 / 6.07 (+59%) |
| MedTek Research 01 (21680 ent) | **32.4 FPS / 30.83 ms** | 53.4 FPS / 18.71 ms | +12.12 ms (+39%) | 67.9 / 14.73 (+52%) |
| FO4 Dugout Inn (9211 ent) | **55.9 FPS / 17.89 ms** | 74.3 FPS / 13.46 ms | +4.43 ms (+25%) | 107.1 / 9.33 (+48%) |

FSR Quality nets +12% to +43%, Performance +38% to +59%; `native-aa` loses 2% to 6% (Cornell −2%, Prospector −3%, Whiterun −3%, MedTek −2%, Dugout −6%).

**Against the control (frame ms, `d9a201c71` → `6805b264b`), TAA / Quality:** Cornell 11.73 → 11.38 (−3.0%, run range 11.26–13.44) / 8.36 → 9.10 (+8.9%); Prospector 12.22 → 12.69 (+3.8%) / 9.91 → 11.20 (+13.0%); Whiterun 12.43 → 14.80 (+19.1%) / 7.79 → 8.51 (+9.2%); MedTek 29.41 → 30.83 (+4.8%) / 16.78 → 18.71 (+11.5%); Dugout 15.98 → 17.89 (+12.0%) / 10.60 → 13.46 (+27.0%). Four of five scenes are slower on both columns (R6a-regress-24). The control itself reads 1.2–5.7% slower than its own 2026-10-22 record (Cornell 11.59 → 11.73, Prospector 11.93 → 12.22, Whiterun 11.94 → 12.43, MedTek 28.22 → 29.41, Dugout 15.12 → 15.98), with identical entity counts, so the machine or toolchain moved by that much since; read the HEAD figures against the control, not the old record.

**What the comparison does not control:**
- *Population.* Draw streams match to within 1% (Prospector 814/221b/62c on both; Dugout 1394 vs 1401; Whiterun 1285 vs 1289; MedTek 7945 vs 8062; Cornell identical), but entity counts moved: Prospector 2359 → 4261 (+81%), Whiterun 5853 → 6675 (+14%), MedTek 24923 → 21680 (−13%), Dugout 9254 → 9211, Cornell 37 → 39. The extra entities draw nothing; the cause is not traced here.
- *Ray tier.* The adaptive ray budget settles per run and the harness does not pin it. FSR Quality ran at the same tier on both builds on all five scenes (Cornell 2, Prospector 2, Whiterun 3, MedTek 0, Dugout 2). The TAA column did not: Prospector settled at tier 0 on HEAD (3 of 3 runs) against 0 / 1 / 1 on the control, and Whiterun at 0 / 1 / 0 against 1 / 1 / 1, so those two TAA deltas are partly tier. Whiterun HEAD TAA `gpu_main` is bimodal (12.3, 12.7, 6.3 ms) with wall time steady: use frame ms. Prospector TAA `gpu_main` is likewise 5.0–5.6 on HEAD and 4.7 / 10.7 / 10.8 on the control, which is why the frame-ms column is the one quoted.
- No scene mounts `--scripts-bsa`, so this record cannot see the Papyrus interpreter (first Known Issue).

**Neural denoiser budget input — à-trous stage cost (2026-12-12, `b58e9f687`; [PRD](docs/prd/neural-denoiser.md) NDN-MEAS-006, [#8019](https://github.com/matiaszanolli/ByroRedux/issues/8019)).** GPU ms per frame, lower / upper bound: Cornell 0.232 / 0.284; Prospector 0.247 / 0.307; Whiterun 0.240 / 0.299; MedTek 0.226 / 0.283; Dugout 0.171 / 0.226. Lower is `gpu_svgf` with the stage on minus with it as a copy (`r.dbg +0x4000`); upper is `gpu_svgf − gpu_shadow_filter`, which still holds SVGF temporal. RTX 4070 Ti, `--bench-mode renderer-static`, ray tier 2, FSR Quality at 853×480, one `--bench-hold` launch per scene: **not comparable with the table above.** A fix for #8014 that changes SVGF moves both bounds. [Full method and limits](https://github.com/matiaszanolli/ByroRedux/issues/8019#issuecomment-7655609426).

### Lighting fidelity (M-LIGHT, [PRD](docs/prd/reference-lighting.md))

| Term | State | Worst gated reading ≤ limit (floor), from the exit runs; not re-run since |
|---|---|---|
| L1 penumbra | **S2**: no A2 or thin-rod budget | A2 width error 0.025 % local, 0.42 % sun (no limit; floors ≤ 6e-4); thin rod 8.7e-3 mean / 2.3e-2 p95 (no limit); A4 lit-band mean 9.2e-4 ≤ 1e-3, p95 1.6e-3 ≤ 2.06e-3; A3 0.0129 ≤ 0.02 (6e-5); A14 0.0095 ≤ 0.05 (0.048) ([A2/A4](docs/audits/MLIGHT_phase3_A2A4A5_2026-11-18.tsv), [A3/A14](docs/audits/MLIGHT_A3_exit_2026-11-18.tsv)) |
| L2 contact | **S3** | A5 plank 1.53e-3 ≤ 2.04e-3 mean (3.9e-5), 7.5e-3 ≤ 1.01e-2 p95 (1.1e-4); every other caster within its limit. Re-run and re-frozen 2026-12-05 ([record](docs/audits/MLIGHT_a5_refreeze_2026-12-05.md), [A5](docs/audits/MLIGHT_a5_refreeze_2026-12-05_confirm.tsv)) |
| L3 sky IBL | **S3** | A6 probe energy error 0.033 ≤ 0.1 (2.5e-5), p95 0.34 ≤ 0.45 (1.4e-3); contact band 0.155 ≤ 0.200 (3.5e-4); A17 2.3e-3 ≤ 5.0e-3 (2.8e-5) ([A6/A17](docs/audits/MLIGHT_phase4_exit_gates_A6A17_2026-11-22.tsv)) |
| L4 GI | **S2** | Phase 2 exit tier-3 deficit 1.00 / 0.93 / 1.00 (floor / back wall / ceiling; 0.42 / 0.42 / 0.33 with the RT-LOD gate off, entry 0.82 / 0.82 / 0.79; floors ≤ 2e-3); A8 passes |

| Scene | Settled tier TAA / FSR Q (oscillation) | Pinned-tier ms TAA / FSR Q |
|---|---|---:|
| Cornell | 1 / 2 (0 / 0) | 13.14 / 9.89 |
| Prospector | 0 / 1 (0.42 / 0.34) | 9.75 / 10.55 |
| Whiterun BanneredMare | 1 / 3 (0 / 0) | 13.62 / 9.65 |
| MedTek Research 01 | 0 / 0 (0 / 0) | 27.73 / 16.36 |
| FO4 Dugout Inn | 0 / 1 (0 / 0.01) | 15.51 / 12.40 |

Phase 1b baseline (`688f42705`, RTX 4070 Ti, 1280×720, stepped orbit, tier histogram past a 240-frame warm-up); frame time is the 3-run median with the tier pinned there. The baseline is 2380 commits old at the Session 126 close (Session 108's Phase 2 exit A13 last checked cost against it); re-run `scripts/m-light-baselines.sh` before citing it.

### Texture streaming (M39)

Streaming off → on, release build, RTX 4070 Ti; settle is the on arm. Resident, floor-ready and settle were re-measured on 2026-12-07 (one run per arm) after the wanted pass began sizing for the render extent and sampler mip bias (#6629): it had kept drawn textures one level short under FSR, and the fix raises MedTek's settle from 1.5–1.7 s to 3.2–3.3 s on the same build. Starfield's first three columns are the mean of two runs per arm on 2026-12-07 (`dbccb92ae`); its frames take about 0.5 s in that cell with streaming off or on, so its settle is some 33 frames. The A8 column was re-measured on 2026-11-25 (`612bb68a8`, after #7417) as session-peak resident ÷ budget; Starfield's was re-measured on 2026-12-27 (`d4078ddf5`, run record §12.10). A10 passed one 30-minute soak on 2026-11-29 (70 cycles, peak 40.9 MiB resident on a 96 MiB budget); engine memory still rose in later cycles, and both arms failed the memory-growth gate on 11-26. A11 passed on FO4 on 2026-12-07 with a noise seed per judged run (run record §12.7). Since 2026-12-07 the default (Auto) streams BA2 DX10 sources, so the FO4 and Starfield "on" figures are what a default run does; the BSA games' "on" figures need the setting On. Open: the default for BSA and loose sources. [PRD](docs/prd/texture-streaming.md) · [run record](docs/engine/texture-streaming.md#126-reads-in-flight-and-eviction-order-7417-2026-11-25-and--26).

| Scene | Resident MiB | Floor-ready ms | Settle ms | A8 budget → peak MiB (ratio) |
|---|---:|---:|---:|---|
| FO4 MedTekResearch01 | 776.5 → 189.9 | 3 734 → 1 923 | 3 030 | 120 → 121.7 (1.014); 100 → 101.7 (1.017) |
| FNV GSProspectorSaloonInterior | 96.1 → 58.4 | 587 → 478 | 673 | 30 → 30.4 (1.013); 24 → 24.4 (1.017) |
| Skyrim SE WhiterunBanneredMare | 399.0 → 85.2 | 1 662 → 1 184 | 1 006 | 40 → 40.5 (1.013); 30 → 30.5 (1.017) |
| Oblivion AnvilHeinrichOakenHallsHouse | 14.4 → 10.9 | 373 → 296 | 227 | 9 → 9.1 (1.011); 8 → 8.1 (1.013) |
| FO3 MegatonMoriartysSaloon | 40.0 → 28.0 | 388 → 300 | 457 | 15 → 15.1 (1.007); 13 → 13.1 (1.008) |
| Starfield citycydoniamainlevel | 2 031.9 → 199.7 | 12 095 → 8 121 | 18 017 | 140 → 143.3 (1.024); 115 → 118.3 (1.029) |

### Memory residency

Host RAM and process VRAM in MiB, release `9a2f2518c`, RTX 4070 Ti, 2026-12-03, in the reference configuration of the [PRD](docs/prd/memory-residency.md) §7.2: median of 3 runs (the exterior shows both of its valid runs; the third was paged out). Budgets follow Phase 1. [Record index by category](docs/engine/memory-budget.md#index-by-category). The 30-minute FNV soak holds flat with texture streaming off and on since the #7718 fix, and gates it since 2026-12-09 (MRS-GRW-003, Q8 bound 1.10): last ten cycles against cycles 11–20, 1.008 and 1.008 over 103 and 102 cycles, resident plus swapped, release `f2cac5a04` ([session growth](docs/engine/memory-budget.md#session-growth)). Records on demand (Phase 6, closed 2026-12-14): on FO4 MedTek 01 the placed references the index holds, with their release entries, take 37.3 MiB against 206.6 before the release, plus a 25.2 MiB locator ([exit measurement](docs/engine/memory-budget.md#phase-6-exit-measurement-2026-12-14)). Starfield wave 2 (Phase 7, closed 2026-12-15): `citycydoniamainlevel` with streaming on reaches `bench-hold` at 5,443 MiB peak RSS and 3,858 MiB process VRAM against 8,192 / 4,096, swap 0, with `dead_texture_roles_mib=0.0` (MRS-G-005, MRS-TEX-002); `aaaMarkers` with streaming off holds 2,709 MiB RSS after load, 1,003 MiB VRAM and `placed_refs_other=0`, 988 MiB below the superseded draft's 3,697 MB baseline ([exit measurement](docs/engine/memory-budget.md#phase-7-exit-measurement-2026-12-15)).

| MiB | FNV Prospector | Skyrim SE BanneredMare | FO4 MedTek 01 | FNV WastelandNV 0,0 | Oblivion Oaken Halls | FO3 Megaton house |
|---|---:|---:|---:|---:|---:|---:|
| Peak RSS | 1 816 | 2 123 | 3 210 | 4 458 · 4 479 | 2 479 | 1 878 |
| RSS after load | 1 816 | 2 123 | 3 210 | 4 202 · 4 297 | 2 479 | 1 878 |
| Process VRAM | 989 | 1 394 | 1 886 | 3 083 | 844 | 856 |

### Worker pool

Shipped 2026-12-07 ([PRD](docs/prd/worker-pool.md), Phases 0 to 4; figures of that day on 32 hardware threads, 16 workers): all seven kinds of background work run on the pool ([design](docs/engine/worker-pool.md) §16). Private pool or thread sites left: **0**, from 7, outside the movie decoder and the debug server; live threads on a New Vegas exterior stream fell from 80 to 64. On that stream (three cell crossings): largest wait 73.7 ms for a height map, 31.8 ms for a mask derivation, 8.2 ms for a texture read and under 2 ms for model parses, prefetch reads and tree growth; longest run 69.7 ms (mask) and 13.6 ms (parse); a Starfield material-database index runs 1.76 s and holds the whole 256 MiB Background budget. Worst frame over 10 interleaved runs per build: median 324.5 ms against 313.7 ms before Phase 3 (allowance +54.3 ms). Runnable background threads: at most 5 before and 4 after on the stream, 4 to 5 before the pool on a grid load ([census](docs/engine/worker-pool-census.md) §6, §8). Phase 4 (#7796) makes the thread count, the class caps, the byte budgets and the long-wait bound settings (`workers.*`, applied at start). Default limits on the same stream, warm caches, one run, 924 frames sampled, for Visible / Streaming / Background: wait p50 0.02 ms or less (per class and per kind) and largest 43.0 / 1.9 / 0.8 ms; threads busy, mean 0.03 / 0.01 / 0.00 % of 16 workers and most at one sample 2 / 1 / 0; most bytes held 30.7 / 196.2 / 7.0 MiB. Run time p50 and longest by kind: mask 5.23 and 74.6 ms, texture read 0.62 and 8.3, height map 1.00 and 1.5 (33.9 and 39.3 with the height cache cold), model parse 0.23 and 13.6, prefetch read 0.30 and 3.2, tree growth 0.80 and 1.0; the Starfield index is one build of 1.76 s (Phase 3 run). The busy sample is taken once a frame, so it misses jobs that start and end between two samples. Worst frame re-run on the final code against the build before the pool (10 interleaved runs each, same allowance): median 324.4 against 297.7 ms on the stream and 195.3 against 177.5 ms on the still pose.

### Compatibility matrix

NIF rates come from `cargo test -p byroredux-nif --release --test parse_real_nifs -- --ignored parse_rate`, which sweeps every archive in `Game::mesh_archives()` plus the present-only `optional_mesh_archives()` tier (#3369 / #3712). Clean = no `NiUnknown` placeholder and no truncation. Recoverable = the file parses end-to-end. Each row carries its own measurement date. This table is the single home for parse rates; other sections link here instead of restating them. Frame-time figures for the scenes named below are in the bench-of-record, not here.

Music sources come from `cargo run --release -p byroredux-plugin --example music_census -- <base master> <DLC>...` (#6865), base master and official DLC together; each cell is a census of what the data authors and whether its music types resolve under `Data\Music`, not what plays. The [Game Music PRD](docs/prd/game-music.md) §8 coverage (source = translated ÷ authored, playable = files found ÷ translated) comes from the ignored `music::census_tests` (`byroredux`, 2026-11-14); music plays on Oblivion, Fallout 3 and New Vegas ([music.md](docs/engine/music.md)). Video counts come from `scripts/bink-corpus.sh` and the decode rate from the ignored `every_installed_bink_movie_decodes_to_its_last_frame` test (`crates/video`, 2026-11-13: 101 of 101 movies to their last frame, Bink 1 and Bink 2); start sequences from each game's INI and executable defaults ([video-playback.md](docs/engine/video-playback.md)). Menu surfaces (M48, PRD §8) come from `ui.coverage` on a running engine, pinned by `menu_drivers::tests::wave_one_menu_surface_coverage_is_the_published_one`: of the menus the registry builds from the Phase 0 inventory, how many the engine can put up on the game's movie (S1, and how many of those it feeds), its document (S2), a native page (S3), and how many have no surface (S4, the request is recorded). The remaining S1 / S2 menus without a feed are #7042.

| Game              | Archive       | NIF parse rate (clean / recoverable) | Verified content | Music sources | Video (`Data\Video`) | Menu surfaces (M48) | Skill-use leveling |
|-------------------|---------------|--------------------------------------|------------------|---------------|-------|-------|-------|
| Oblivion          | BSA v103      | **100%** (9 612 / 9 612) · recover 100% — includes the eight vanilla DLC archives (2026-09-07, #3925) | Interior (Anvil Heinrich Oaken Halls). Exterior Tamriel `(0,0)` r1 passes the image-health and environment-value gates ([`exterior-readiness-plan.md`](docs/engine/exterior-readiness-plan.md)). Distant LOD (M35, measured 2026-11-19): terrain, `_far.nif` placements and tree cards resident at the boundary fixture with no overlap or churn, and no tree moat (first counted 2026-11-27, #7431; the gate counts no placement moat). Actor values (re-measured 2026-11-19): index coverage 70 / 70; `NPC_` 2 482 / 2 482 and `CREA` 914 / 914 carry all 33 standard values; 10 / 10 consumers read them; 72 / 72 engine identities round-trip, and a save loads live in both directions across a changed plugin set. | 1 972 cell `XCMT`, 44 worldspace `SNAM`, 142 region `RDMD` (base + 9 DLC plugins; Shivering Isles is merged into `Oblivion.esm`); 28 tracks in `public`/`dungeon`/`explore`/`battle`/`special`, none in an archive (2026-11-13) **Coverage:** source 100 %, playable 100 % (1 919 cells, 39 worldspaces, 128 regions). | 9 Bink 1, 9 decode; start sequence: four logos + `Oblivion iv logo.bik` | 9 of 54 menus: S2 8 (HUD, dialogue, message box, sleep/wait, level-up, inventory, container, quantity) · S3 1 · S4 45 (2026-11-29, `ui.coverage`) | **16 of 21 skills fed; 18 of 26 UESP actions** (combat 8 / 8, magic 6 / 8, stealth 4 / 10; re-measured 2026-11-22, skill-use leveling SHIPPED with 15 of 15 Phase 0 verify items closed ([PRD](docs/prd/oblivion-skill-use-leveling.md) §8); #7051, #7081, #7055, #7054, #7056 — [`skill-use.md`](docs/engine/skill-use.md) §3 lists what is unfed and why). Player cast (SHIPPED 2026-11-22): 6 of 6 schools fed, 8 of 8 refusals with a named test ([PRD](docs/prd/player-spellcasting.md) §8). Player bow: 2 of 2 games shoot and damage (Oblivion, Skyrim), 7 of 7 refusals with a named test, Marksman fed, Skyrim Archery unfed ([PRD](docs/prd/player-archery.md) §8) |
| Fallout 3         | BSA v104      | 100% (17 172 across 6 archives, base + 5 DLC; 2026-08-28) | Interior (Megaton, 929 REFRs). Exterior wired. Distant LOD (M35, measured 2026-11-19): Wasteland draws terrain, `blocks\` quads and `.dtl` trees (108 of 108 `.dtl` files parse); straddling level-4 quads are holed per cell and alpha tested against their atlas (2026-11-27, DLOD-OBJ-005, -008): object moat 0 at Wasteland `(0,0)` at radius 3 and the default radius; level-8 quads touching resident ground are still dropped whole. The `.dtl` trees are retired per cell, with no tree moat or overlap there, standing or crossing cells (2026-11-27, #7431; [PRD](docs/prd/distant-lod-completion.md) §3.2). The MegatonWorld boundary fixture draws no object quad, so its `object_moat_cells=112` does not measure the Wasteland's join. | 616 cell `XCMO`, 19 worldspace `ZNAM`, 0 region `RDMO`, plus 17 legacy cell `XCMT` and 2 region `RDMD` (base + 5 DLC); 31 music types: 22 files and 6 folders resolve, 2 missing, 1 silent (`1NoMusic`); all five default music objects resolve, the two the executable reads (Default, Battle) among them; its stings are the `MUSDeath` / `MUSSuccess` sounds (#6901) (2026-11-13) **Coverage:** source 100 %; playable 99.8 % of cells, 93.3 % of music types, all default objects. | 35 Bink 1, 35 decode; no launch sequence, new-game `Fallout INTRO Vsk.bik` (#6897) | Inventory, containers, quantity, barter, sleep/wait, loading, pause, level-up and VATS (S2, #7042, #6648); broader coverage in wave 2 (#6668) | — (not a skill-use game) |
| Fallout New Vegas | BSA v104      | 100% (20 746 across all 11 mesh-bearing archives; 2026-08-28) | Interior (Prospector Saloon, a bench-of-record scene). Exterior 7×7; Lake Mead water traversal (W1). Distant LOD (M35, measured 2026-11-19): terrain and `blocks\` quads resident with no overlap; straddling quads are holed per cell and alpha tested against their atlas (2026-11-27, DLOD-OBJ-005, -008): object moat 52 → 0 at the boundary fixture. On the map's west edge, at `(-18,0)` default radius, the 164 moat cells counted equal the number of cells there with no authored `blocks\` file. Reversed-Z far-decade depth codes (2026-11-07, 100 000–400 000 BU, pinned pose, before → after): 407 → 6 427. | 394 cell `XCMO`, 6 worldspace `ZNAM`, 44 region `RDSB` + 11 `RDSI` (base + 9 DLC); 29 music types: 15 files resolve, 13 missing (the `Default*` folders and death / success stings are not shipped), 1 silent; 144 media sets, all 362 track paths resolve; 101 controllers, 689 audio markers (2026-11-13) **Coverage:** source 100 % (audio-marker areas by faction presence and relation, #6904, #6906; 6 silent while no faction actor is found); playable 100 % of marker sets and battle sets, 0 % of cell and default music: the `Default*` folders are not shipped, silent in the original too (#6900). | 1 Bink 1 (`FNVIntro.bik`), decodes; no start sequence | 18 of 49 menus: S2 13 (HUD, dialogue, message box, inventory, containers, quantity, barter, sleep/wait, loading, pause, level-up, VATS, recipes) · S3 5 · S4 31 (`ui.coverage`) | — (not a skill-use game) |
| Skyrim SE         | BSA v105 LZ4  | 100% (**33 468** across 8 archives — the two base + `_ResourcePack` + five CC/AE + `Animations`; #3712 added the 44-NIF Animations archive, re-measured 2026-09-29) | Interior (WhiterunBanneredMare, a bench-of-record scene, with equipped named NPCs). Exterior Tamriel with `.btr`/`.bto` LOD. `.btt` tree LOD too, no object or tree moat at the boundary fixture (M35, measured 2026-11-19). Reversed-Z far-decade depth codes (2026-11-07, 100 000–400 000 BU, pinned pose, before → after): 14 → 119, from about 120 samples. MQ101 plays end-to-end. **Hand-reader cohort** (2026-11-24, baseline `66668ed4b`): 776 / 785 unique attachments admitted by the VM (98.9%), comprising `TrapOilPool` 733 / 733 and `TrapExplosiveGas` 43 / 43. `TG02Beehive` 0 / 7 stops at `ModObjectiveGlobal` and `TGTQ04BannerBurnScript` 0 / 2 stops at `PlayGamebryoAnimation`, both in `OnDestructionStageChanged`. [Census method](docs/prd/hand-equipment.md#8-metrics). | Authored location and battle music plays (xWMA); selection order provisional ([music.md](docs/engine/music.md)); exterior playback and combat takeover checked on a live audio backend (`0ee86586a`, [smoke](docs/smoke-tests/xwma-music.sh)); source coverage not published, #7416 open | 1 Bink 1 (`BGS_Logo.bik`, the start sequence), decodes | 28 of 46 menus: S1 26 (9 fed: HUD, dialogue, message box, inventory, container, barter, sleep/wait, loading, console) · S3 2 (including Book Menu) · S4 18 (`ui.coverage`) | — (not a skill-use game) |
| Skyrim LE         | BSA v104 zlib | 100% (**22 466 / 22 466**, `Skyrim - Meshes.bsa`; gated since fb8173fe0) | Parse only. | — (music not verified on LE) | — (not measured) | — (wave 2, #6668) | — (not a skill-use game) |
| Fallout 4         | BA2 v1/v7/v8  | **100.00%** (**235 082 / 235 082**) · recover 100% — all 8 mesh-bearing archives, including 9 073 `.bto`/`.btr` LOD meshes (2026-08-29, #3466) | Interior (MedTekResearch01 and Dugout Inn, bench-of-record scenes). CSG precombines (M49). Commonwealth exterior streaming. `.btr`/`.bto` distant LOD with no object moat at the boundary fixture (M35, measured 2026-11-19). Reversed-Z far-decade depth codes (2026-11-07, 100 000–400 000 BU, pinned pose, before → after): 498 → 22 920. | Authored location and battle music plays (xWMA); selection order provisional ([music.md](docs/engine/music.md)); exterior playback and combat takeover checked on a live audio backend (`0ee86586a`, [smoke](docs/smoke-tests/xwma-music.sh)); source coverage not published, #7416 open | 14 Bink 2 + 1 mod Bink 1, 15 decode; start sequence `GameIntro_V3_B.bk2` | — (wave 2, #6668) | — (not a skill-use game) |
| Fallout 76        | BA2 v1        | **100%** (**102 980 / 102 980**; re-measured 2026-10-03 (#4628) over 5 of the 20 mesh-bearing archives (Meshes, StaticMeshes, both `GeneratedMeshes`, Startup) — #3461 (2026-09-02) closed the 3 056-NIF truncation tail the 2026-08-29 sweep found, so the old `GeneratedMeshes02` 0.00% / `GeneratedMeshes01` 95.03% split no longer exists) | Parse only. | — Wwise banks (MUS-NG-005) | 4 Bink 2, 4 decode; out of scope (BIK-NG-005) | — (out of M48: no cell loads) | — (not a skill-use game) |
| Starfield         | BA2 v2/v3 LZ4 | **100.00%** (**120 543 / 120 543**) · recover 100% — all 13 mesh-bearing archives (2026-09-24, #4440) | Walkable Cydonia interior. `BSWeakReferenceNode` still leaves an undecoded remainder in `starfield_tail`; the 100% is recovery, not decode. | — Wwise banks (MUS-NG-005) | 36 Bink 2, 36 decode; start sequence `BGS_LOGO_1080p_BinkVersion.bk2` | — (out of M48, PRD Q6) | — (not a skill-use game) |

**xWMA decoder coverage (2026-12-01).** Skyrim SE reached the declared frame count on **75,288 / 75,677** entries (99.49%), with 269 / 269 music tracks and 75,019 / 75,408 voices.
Fallout 4 reached it on **122,785 / 123,023** (99.81%), with 6,381 / 6,463 `sound\fx` entries, 459 / 459 music tracks and 115,945 / 116,101 voices.
The pinned FFmpeg 9.1 CLI matched all 198,700 entries sample for sample, including the 627 that ended short of `dpds` and still need the Windows decoder check.
These are decoder counts before playback route limits. [Phase 1 results](docs/engine/xwma-phase1-results.md).

### SpeedTree trees

`.spt` decoding and generation (2026-12-09; [per-family, per-file and per-variant tables](crates/spt/docs/coverage.md)); the other [PRD](docs/prd/speedtree-geometry.md) §8 measures are not published yet. Consumed and Provisional tags are what the generator reads; it grows trunk, branches and leaf cards, and the engine draws them in place of the placeholder only with `render.tree_geometry_preview` on (off by default; [EXAL trees](docs/engine/exal-trees.md)). Two names it reads, the level and leaf-map counts, are verified. About three in four Decoded tags are section markers with no value. Generation coverage counts models whose every variant is Generated and says nothing of shape: of the four Phase 2 species, counted once per game, 4 of 6 pass the [per-tree checks](crates/spt/docs/comparison.md), which do not judge likeness; the defaults behind them are [compared with their rivals](crates/spt/docs/readings.md) on the tuning set.

| Game | Walk coverage | Tags present | Consumed (structural / generator-fit) | Provisional | Decoded | Raw | Generation coverage, models (tuning · held out) |
|---|---|---:|---|---|---:|---:|---|
| Oblivion, with Shivering Isles | 139 / 139 files | 38 763 | 0.7 % (278 / 0) | 29.4 % | 8 807 | 18 285 | 76 of 77 · 58 of 62 |
| Fallout 3 | 10 / 10 files | 2 839 | 0.7 % (20 / 0) | 30.0 % | 638 | 1 330 | 6 of 6 · 3 of 3 |
| Fallout New Vegas | 10 / 10 files | 2 839 | 0.7 % (20 / 0) | 30.0 % | 638 | 1 330 | 3 of 3 · none held out |

---

## Active Roadmap

Priority: **shortest path to a playable cell**, not shortest path to a
shinier frame. The renderer is mature and the content pipeline parses
recoverably across every target; the bottlenecks are *consumers* — systems
that make parsed data do something on screen, at the speakers, or in play.

**Two axes.** Milestones (`M…`) ship user-visible capability.
Risk-reducers (`R…`) are structural fixes flagged in the 2026-04-22
architectural review — not features, but prevention work that gates a
specific milestone.

### Playable vertical slice

**Closed 2026-10-01.** All six phases (P0 input → P5 persistence and soak)
were closed by live gates on one console-free Skyrim route. The phase-by-phase
evidence is in
[`docs/engine/playable-vertical-slice.md`](docs/engine/playable-vertical-slice.md),
and the one-liner is under [Completed Milestones](#completed-milestones).
Open follow-ons, none of them a slice blocker:
- Skyrim `p2-melee-core.sh` passes end to end since #5161 (`5ae7f8ad4`) and
  #5246 contained the ragdoll solver explosion. #5352 closed the
  recovery-substep gap in that clamp (`1efdfda4a`), and rapier 0.36's BVH
  broad phase removed the multi-SAP panic class outright (#5488).
- P1: Skyrim's W1 water leg runs since 2026-10-26 on the northern sea shore (Tamriel (-9,-16)); the Riverwood bank wedge that blocked it is still an open character-controller defect. P4's
  greeting / line-lifetime / force-greet layers landed with #5367
  (Skyrim force-greet and voice remain). Gamepad sources are not started.

**Second route: Fallout: New Vegas (2026-10-22).** P0–P5 run on the FNV fixture, with
FNV P3/P4 twins (`p4-fnv-quest-route.sh`, `p5-fnv-quest-persistence.sh`): VCG02 opened by
Sunny's force-greet and moved by ObScript result scripts. Found and fixed: stage/dialogue
result scripts never ran, a force-greet loop behind #6052, link-only topics refused, two VM
defects, tuple-keyed maps failing JSON saves, #5155. HUD gains the rad gauge. Detail:
[`playable-vertical-slice.md` §Second route](docs/engine/playable-vertical-slice.md#second-route--fallout-new-vegas-2026-10-22).

### Milestone tiers

Tiers 1 (playable exterior), 2 (actors visible and animated) and 4 (save/load)
are closed. Their milestones are listed under
[Completed Milestones](#completed-milestones), and their full rows are in
[`roadmap-history.md` §5](docs/archive/roadmap-history.md#5-tier-17-milestone-tables-with-full-rows).
The rows below are the open ones: a shipped summary, the open scope, and the
design doc.

#### Tier 3 — Scripting runtime

| #     | Milestone | State | Depends on |
|-------|-----------|-------|------------|
| M47.3 | ObScript VM (quests + object scripts) | **Shipped (2026-10-18), live-verified on FNV by `docs/smoke-tests/m47-3-obscript.sh`** (object-script attach, `OnLoad`, `OnTriggerEnter`, `OnDeath`, item `OnAdd`, `PlayGroup`; quest ticking earlier) **and measured against the three masters for the rest.** An SCDA bytecode interpreter (opcode ids recovered by aligning each script's `SCTX` source with its bytecode over the masters; `obscript_tools` measures it) runs on one host, `ObScriptCommandHost`, owned by a quest, a placed reference or an inventory item; it models **96 % / 93 % / 94 %** of the call-site lines of FNV / FO3 / Oblivion (`obscript_tools names <ESM> all`). **Quests (phase 1):** each running quest's `GameMode` ticks on the authored `QUST` delay (`SetQuestDelay` overrides, saved) and lowers onto `QuestStageState` / `Globals`; messages reach the native UI; FO3/FNV objective commands; getters through the M47.1 evaluator (id = `0x1000` + CTDA index). **Phase 2:** reference-bound actions (`Enable`/`Disable`/`MoveTo`/`EVP`/`Activate`/`AddScriptPackage`, `FORMAT_MAJOR` 110) and the object-script blocks (`GameMode`, `OnLoad`, `OnDeath`, `OnActivate` replacing default processing, the three trigger blocks), locals in the saved `ScriptVariables`. **Phase 3:** three expression-grammar gaps that had made whole classes of vanilla expressions wrong are fixed — a call on a reference (`' r<ref>' 'X'…`, 14 % of FNV's expressions), remote variables (`Quest.var`, read and written by ordinal) and `' Z'` reference literals — plus exact reference variables (`VmState::ref_locals`; saved as two 16-bit halves, no shape change) and an effect bridge that lowers ~60 commands onto the Papyrus `Effect` runtime (items, combat, factions, locks, perks, spells, ownership, `PlaceAtMe`, `MarkForDelete`, `Say`/`SayTo`, `StartConversation`, `Enable`/`DisablePlayerControls`, `ShowMessage`, …) and the GECK actor-value codes (`GetAV`/`SetAV`/`ModAV`/`ForceAV`/`DamageAV`/`RestoreAV`, table checked against every vanilla call by `obscript_tools avcodes`). More getters (`GetLinkedRef`, `GetParentRef`, `GetItemCount`, `IsInCombat`, `GetCurrentTime`, …; the `GameHour` global now follows the clock), and more blocks: `OnHit`/`OnHitWith`, `OnStartCombat`/`OnCombatEnd`, `OnPackageStart`/`Done`/`Change`, `SayToDone`, and the item blocks `OnAdd`/`OnDrop`/`OnEquip`/`OnUnequip` (`RemoveMe` ends the block). **Placement and animation:** `GetPos`/`SetPos`/`GetAngle`/`SetAngle`/`Rotate`/`GetScale`/`SetScale` (axis arguments decoded), the image-space-modifier trio, `AutoSave`, `GetSitting`, and `PlayGroup`/`IsAnimPlaying` on a placed object's own `NiControllerSequence`s (`NamedSequences`, captured at NIF import). The phase-1 note that MS23 self-advances to stage 90 live is withdrawn: it predates the call-on-a-reference fix, and MS23's gates are distance-gated. **Caster, world and bookkeeping (close-out):** a caster runtime (`magic_effects.rs`: `Cast`, `CastImmediateOnSelf`, `Dispel`, `HasMagicEffect`, the `ScriptEffectStart`/`Update`/`Finish` blocks, `OnMagicEffectHit`, scripted ingestibles through the menu's `Consume`), `PlayIdle` on the KF games and `PickIdle`, `Look`/`StopLook` head tracking, `PlayMagicShaderVisuals` (the EFSH fill glow) and `TriggerHitShader`, `ForceWeather`/`SetWeather`, `Resurrect`, `OnReset`, `OnDestructionStageChange`, `IsInInterior`/`GetInWorldspace`/`GetOpenState`, Pip-Boy notes, a kill ledger (`GetDeadCount`/`IsKiller`), `IgnoreCrime`/`SetAlert`/`GetDetected`/`SendAssaultAlarm`, `DropMe`, `RemoveAllTypedItems`, `GetGS`, `FORMAT_MAJOR` 111. The live gate `docs/smoke-tests/m47-3-obscript.sh` runs the object blocks, `PlayGroup`, a chem's script effect, `Resurrect` and the getters on FNV; the exterior weather switch and `PlayIdle` were checked live too. **What is left is a tail of single commands** (about 4-7 % of call-site lines), each blocked by state the engine does not keep — a crime system that raises and consumes the (stored) bounty/fame ledger (witnessed Oblivion theft, assault and murder raise it since 2026-10-23; since 2026-10-24 a witnessed crime calls the guards, a wanted player is rushed on sight, guard dialogue reads the bounty, and `PayFine`/`PayFineThief`/`GoToJail` run), Oblivion path grids, a disposition value, the calendar's weekday epoch, a knockdown cycle, a fast-travel/challenge UI; the table in [`scripting.md`](docs/engine/scripting.md) names each. Detail and the full table: [`scripting.md`](docs/engine/scripting.md). | M47.2, M42.10 |

#### Tier 5 — Renderer polish (quality, not capability)

| #     | Milestone | State | Depends on |
|-------|-----------|-------|------------|
| M39   | Texture streaming | Mip-chain-aware loading: upload low mips immediately, stream high mips on demand. Memory budget with LRU eviction. **Phases 0–1 closed (2026-11-03):** BA2 chunk and BSA mip census plus design ([`texture-streaming.md`](docs/engine/texture-streaming.md)), mip-range uploads, floor-first residency, `tex.residency`. **Phases 2–4 built (2026-11-04):** BA2 DX10 reads from a mip level down, a streamer pool, a per-frame wanted-mip pass (0.5 ms on MedTek), the `tex-stream:` bench line, a texture budget derived from the live device-local budget with oldest-last-wanted eviction and counted declines (`render.texture_budget_mib`), BSA floors from one extraction. Zero deficits and churn at settle ([tables](docs/engine/texture-streaming.md#12-measured-results-2026-11-04)). **Default (2026-12-07):** Auto / On / Off, with Auto streaming BA2 DX10 sources. **Phase 4 (2026-12-08):** BSA floor extraction (`dd50745c1`). **Open gates:** the default for BSA and loose sources. [PRD](docs/prd/texture-streaming.md) ACTIVE 2026-11-25, tracking #6626; current figures under [Texture streaming](#texture-streaming-m39). | — |
| M29.3 | Pre-skinned raster path | Make `triangle.vert` read pre-skinned vertices from the per-entity `SkinSlot` output instead of doing inline bone blending, and re-add the `VERTEX_BUFFER` usage dropped in #681. This saves ~50 ALU ops per skinned vertex, but makes raster depend on the compute pass. The recorded precondition is that the compute + BLAS-refit chain has proved stable on visible animated content. | `1ae235b`, #681 |

#### Tier 6 — Engine infrastructure

| #     | Milestone | State | Depends on |
|-------|-----------|-------|------------|
| M24.2 | ESM Phase 2 — QUST stages + PERK entries | **QUST done:** [`parse_qust`](crates/plugin/src/esm/records/misc/quest.rs) covers startup/shutdown stages, conditional log entries, objectives, and version-aware targets with load-order remapping, and the scripting runtime consumes all of it. **PERK:** all three PRKE entry bodies decode, with per-function EPFD and per-entry CTDA; the decode residue closed (#6652). **Metrics** ([PRD](docs/prd/perk-entry-points.md) §8): decode mismatches 0 on Fallout 3, New Vegas, Skyrim SE, Fallout 4 and Starfield (#6652; Skyrim LE not run); body coverage 3 of 3 (Quest, Ability, Entry Point) on Fallout 3, New Vegas, Skyrim SE and Fallout 4 (`perk_body_census`, 2026-11-22). Hooks (2026-12-30, `vanilla_hook_coverage_and_fireability`; hook coverage / fireability / classification): Fallout 3 38/42 entries, 35/38, 20/22 hooks; New Vegas 124/143, 119/124, 53/53; Skyrim SE 123/449, 114/123, 10/66. What cannot fire is all unmodelled conditions, none a missing tab subject. Phase 2 (#6654, 2026-11-08): Quest and Ability entries follow the actor's perks, level-up applies the record's gates, `perk.hooks` / `perk.compose`, and a hook catalog covers every FO3/FNV (0–73) and Skyrim (0–91) hook. **Phases 3–4 so far (2026-11-09):** Fallout 4 has its own dialect (`PerkEntryPointDialect::Fallout4`, hooks 0–157 catalogued from xEdit, descending priority order, AVIF-named actor-value operands); weapon damage, carry weight and Add Leveled List On Death compose on it through the calculation table, an applied entry with a bound `EPFB` fragment reports its run, and FO3/FNV *Calculate To Hit Chance* (8) composes onto the VATS chance. **Activate (2026-11-10):** a passing FO3/FNV or Skyrim *Add Activate Choice* entry holds the player's activation on the message-box page (default verb, then its `EPF2` label); a pick runs the embedded script on the activated reference or reports its Skyrim fragment and casts *Apply Spell*, and Run Immediately / Replace Default run beside or in place of the activation (`perk_activate.rs`). **Open:** FO4's activate leg (#6659, Run Immediately timing), what the vanilla FNV activate perks still need (the sneak stance and `IsSneaking` landed with M65 Phase 1, #6910, so Robotics Expert fires; the Cannibal family and Mister Sandman wait on #6937: `HasBeenEaten`, `StartCannibal`, `StartMisterSandman`), the remaining hook consumers (Player Kill AP Reward and Add Leveled List On Death landed), per the [Perk Entry Points PRD](docs/prd/perk-entry-points.md) (ACTIVE 2026-11-03, tracking #6635). DIAL conversation trees are M43 scope. | R2 |

#### Tier 7 — Deep gameplay systems

| #   | Milestone | State | Depends on |
|-----|-----------|-------|------------|
| MOT | Natural character movement | **Phases 0–1 in progress** (#7435, #7436, #7437): an opt-in 60 Hz gameplay scheduler, camera and actor interpolation and fixed-tick movement replay landed by 2026-12-05. The [clip census](docs/engine/locomotion-census.md) and [movement design](docs/engine/locomotion.md) record source coverage and fallbacks. The [baseline](docs/engine/locomotion-baseline.md) records capsule observations and pending instruments. | M28.5, M42 (Phases 1–3), M45 (Phases 1 and 6), [PHYSAL active ragdoll](https://github.com/matiaszanolli/ByroRedux/issues/7712) (Phase 7) |
| M42 | AI packages | **Shipped:** PACK decode (PKDT/PSDT/PLDT/PTDT, #446). CTDA-gated package selection through the M47.1 evaluator, failing open on out-of-catalog functions (M42.2). Re-evaluation at game-minute boundaries and on Papyrus `EvaluatePackageRequest` (M42.9, #2652). Seven procedures — Sandbox seat with per-marker reservations, Wander, Travel, Follow, Escort, Guard, Patrol — run by default behind a `BYRO_NO_AI_LOCOMOTION=1` kill-switch, with authored per-game walk clips at stride-matched speed and KCC-backed steps (M42.10/M42.11, 2026-09-18). Plus ambient hostility (#4414), disengagement (#4816) and re-seating after a save load (#4815). Eat/Sleep (`00f580e09`, walk through `Transform` #5373) and Dialogue (force-greet, #5367 Phase F, modeled player-targeted Conversations only #5376) run too. FleeNotCombat (`flee_package_system`: flee from the `PTDT` target to its authored distance, or hold at a `PLDT` refuge) and UseWeapon (`use_weapon_package_system`: `PKW3`/`PTD2` decoded; raises the ObScript `UseWeaponRequest` for a specific weapon at a specific target: 60 of 82 FNV packages qualify structurally, those with unmodelled conditions are declined) run (2026-10-24). Accompany runs as a Follow (the target-destination lead is not modelled), and Ambush waits on Guard and gates ambient hostility to its ambush zone. UseItemAt installs Eat's walk-and-sit and is live-gated on Vault 3's Motor-Runner, which also fixed Eat/Sleep's seat step never firing for an actor standing above its marker. Find hunts, takes, attacks, greets or activates its target (`find_package_system`; items by Ammo/Alchemy/Food type or base, the Food Item flag decoded), seats on furniture, activates flora and hunts actor classes; UseWeapon waits for its `PLDT` location and its target to reach the `PLD2` one, fires the actor's own weapon (type 12) or along its facing with no `PTD2`, pauses the `PKW3` midpoint between volleys, honours Always Hit and Hold Fire When Blocked (movable-body ray query), and holds a crouched reload clip through each pause under Crouch To Reload (one per weapon class, `load_sneak_reload_clips`; 2026-12-14); ambient packages honour Once Per Day, Must Complete and Continue If PC Near (#6656, 2026-11-08). **Open:** CastMagic (procedure 11 declines as unsourced-semantics; no FO3/FNV package uses it), the Find object types still declined, UseWeapon's types 21 and 23 (their labels contradict the vanilla data; 22, Weapons: Melee, runs the actor's own melee-class weapon by decision Q1). A sleeper with no bed in range idles (the #5390 sit fallback is retired, AIP-SEAT-004), and creatures never take furniture (#5495). **Phase 1 census (2026-11-08, `real_*_esm_package_install_counts`, PKID-referenced packages):** FNV 1,907 of 1,966 install, FO3 2,573 of 2,834, Oblivion 5,550 of 5,729; re-run for FNV and FO3 on 2026-12-28 (#8053): FNV unchanged, FO3 2,554 of 2,834 (32 now decline a zero-duration window). The FO3/FNV declines that are not `unsourced-semantics` are Dialogue-not-ambient (41 / 207), unmodelled conditions (Find, UseWeapon), Find object type 5, FleeNotCombat / Ambush with no runtime, and on FO3 two Finds with no target and one UseWeapon with no weapon. Also: calendar-aware scheduling, sit-enter beyond FNV/FO3, legacy sleep/lean marker disambiguation, and FO4+ walk sources. NearReference target resolution was deprioritized (~12% of targets resolve). **Schedules (Phase 2, #6658, 2026-11-09):** the weekday origin is resolved once at load onto `GameCalendar` (Oblivion Morndas; FO3/FNV, FO4 and Starfield the Gregorian weekday of the authored start date; Skyrim Morndas on the launch master and Sundas on SE/AE, decision Q2), so `package_weekday` no longer reads the game kind and Skyrim, FO4 and Starfield day constraints are evaluated; the `PSDT` month decodes to one canonical value with the form-version-122 offset applied in `crates/plugin`; a zero-duration window is declined as `unsourced-semantics` in `pack.ambient` and the debug log. Census (`package_schedule_census`, vanilla masters): Skyrim 53 of 5,961 packages day-constrained, FO4 4 of 3,828, Starfield 1 of 3,548, FNV 53 of 4,163 — 0 left unevaluated on any game; 0 month-constrained on any master. **Install rates (2026-11-09, same census, Phases 3-5 not built):** Oblivion 5,402 of 5,729 (the drop from 5,550 is Phase 2's zero-duration windows, 198 packages; Find object types now install through the plugin's per-game translation, 13 object-type declines left), Skyrim 2,006 of 2,315, FO4 522 of 723, Starfield 507 of 847 once the ambient driver walks a package's procedure tree (Phase 3 in part, #6660: Travel, Sleep, Eat, Follow, Escort, Guard, Flee, root Wander and ForceGreet leaves install; before it 1,665 / 360 / 432 installed). Since #7736 (2026-12-05) a Sandbox leaf that forbids sitting reports as a decline, not an install, because it installs nothing: Skyrim 1,909 (97 declined so), FO4 506 (16), Starfield 496 (11). What still declines names its leaves in `pack.ambient`: a Sit leaf installs when its target names a placed reference or the actor's link under a keyword (the Eat runtime seats the actor on that furniture, 2026-12-22) and declines for an alias or the actor itself, a Near Linked Reference location carries its keyword and Travel installs for it (2026-12-22), Fallout 4 and Starfield furniture positions come from the `FURN` `SNAM` (126 seats, 108 beds and 4 leans of Fallout 4's 598 furniture; 424 seats and 56 beds of Starfield's 899; 2026-12-22, AIP-SEAT-007) and Fallout 4 seats on a decoded `.hkx` sit-enter clip while its behaviour graph is paused (Starfield has no sit-enter clip yet), a sleeper on one of its 53 beds that name a mattress keyword (43 raised, 10 floor) holding a decoded lying-down clip, and the ordinary night packages now reach it: a tree's leaves that close their sequences are tried before its lead-ins (`PackProcedure::lead_in`, read from the `PRCB` child counts), so the `Sleep` and `Eat` templates install their Sleep and Eat leaves instead of the Sandbox that only fills their Find (2026-12-23; the Fallout 4 Stacked `Eat` template still sandboxes), and an actor handed over from a seat is stood up out of the furniture's collision on its first blocked step instead of stalling there (`stand_up_point`), UseIdleMarker waits on the furniture state, Travel to an in-cell or alias destination has no reference to name, and Find, Activate, UseWeapon, UseMagic, Orbit, HoldPosition and Wait have no runtime. Starfield's 43 `MT` subgraph entries name `.agx` animation-text tables (`AnimTextData\Tables\Graphs`, present in `Starfield - Animations.ba2`), a format with no reader, so no Starfield actor resolves a graph idle yet. **Cross-space destinations (cross-cell actor travel Phase 0, #6851, 2026-11-13; `inspect cross-space-census`):** pairs of a placed actor and a `PKID` package whose location names a reference; cross-space ÷ pairs, then the hops through load doors (1 / 2 / 3+ / unreachable) in the engine's own `SpaceGraph`: FNV 1,008 of 3,775 (546 / 290 / 77 / 95), FO3 1,199 of 2,813 (737 / 219 / 213 / 30), Oblivion 2,880 of 5,247 (1,530 / 835 / 473 / 42), Skyrim 849 of 1,622 (553 / 200 / 94 / 2), FO4 102 of 426 (62 / 32 / 8 / 0), Starfield 70 of 427 (33 / 9 / 1 / 27); multi-hop share 36 / 36 / 45 / 35 / 39 / 14 %. **Arrival rates (Phase 3, #6854, `docs/smoke-tests/xct-census.sh <game>`, 2026-11-13):** every unloaded actor with a cross-space package sent offscreen, the clock advanced, Arrived ÷ swept: FNV 564 / 617 (91.4 %), FO3 276 / 298 (92.6 %), Oblivion 931 / 965 (96.5 %), Skyrim SE 285 / 537 (53.1 %), FO4 16 / 65 (24.6 %); the rest Unroutable by reason: not persistent (Q3) FNV 16, FO3 8, Oblivion 3, Skyrim 251, FO4 49; a space no load door leaves FNV 37, FO3 9, Oblivion 31; no door into the destination's space FO3 5; no chain of doors Skyrim 1. Starfield has no smoke fixture, so its sweep is not run. Design: [`cross-cell-travel.md`](docs/engine/cross-cell-travel.md). Trace: [`npc-spawn-ai-packages.md`](docs/engine/npc-spawn-ai-packages.md). [AI Packages PRD](docs/prd/ai-packages-completion.md) ACTIVE 2026-11-03, tracking #6634. | M28.5, M41 |
| M43 | Quests & dialogue | **Closed 2026-10-30** (what it leaves to other milestones is named in its last sentence). **Shipped:** the quest core — version-aware stages, logs, objectives and targets; full lifecycle transitions; Papyrus quest effects; save-persistent progress; loaded-reference alias fill with conditions and reservations; faction/inventory injections. `quest.*` observability commands, with [`m43-quest-runtime.sh`](docs/smoke-tests/m43-quest-runtime.sh) driving the production path. **Shipped (2026-10-07):** the Story Manager slice (#5366 Phases 0–1) — `SMBN`/`SMEN`/`SMQN` decode into `EsmIndex.story_manager_nodes` (census floors pinned: 571 nodes / 24 events / 1191 of 1811 Skyrim quests SM-referenced), a dispatcher walking each event's node chain through the M47.1 evaluator into the canonical lifecycle, `KILL`/`CLOC` producers, live-gated by [`sm1-story-manager.sh`](docs/smoke-tests/sm1-story-manager.sh) (six quests on the boot-time CLOC — the pre-decode continue-always placeholder, superseded at Phase 3 by the authored two-start set). **Shipped (2026-10-07):** SM Phase 2 (#5366) — the event payload is the wire format's R1/R2/L1/L2 positional slots (corpus-decoded: `DA08KillFriendNode`'s tutorial killer conditions run on R2, `WIKill06`'s `Victim` alias fills from R1, floors in `parse_real_esm.rs`); `RunOn::EventData` node conditions resolve them, `FromEvent` (`ALFE`/`ALFD`) alias fills bind from the raising event through the P4 refresh, the CLOC producer keys on the cell's `XLCN` LCTN carrying old/new as L1/L2, `GetInFaction` (Skyrim fn 71) joined the M47.1 catalog, and the new `sm.event` console command raises the real marker for live gating (MGSuspension selectivity legs). **Shipped (2026-10-08):** SM Phase 3 (#5366) — the `DNAM` policy bits decoded (0x1 random / 0x10000 do-all-before-repeating / 0x20000 shares-event, anchored on the `*SHARES*`-named nodes and the radiant-cycle cluster) and `RNAM` per-quest reset windows; the walk honors them (random shuffled chains stopping at the first fire, round-robin pools, consume-on-processed for non-sharing nodes — the live boot set is now the authored two-start set with `CRHoldExpansion` as the pinned consume-negative), and node state (fired marks + reset timestamps over `StoryClock`) is save-persistent so a quickload cannot resurrect a fired radiant (round-trip test + the F5/F9 leg of `p5-quest-persistence.sh` extended to the SM-fired `WIGreeting`). **Shipped (2026-10-08):** SM Phase 4 (#5366) — the FO4/SF dialect census: same `DNAM` vocabulary (SF's 0x50001/0x70001 are combinations of the same bits), pools at scale (`RETravelQuests` 44; Minutemen measured 14 links with `HNAM` 72.0h and one `RNAM` decoded to 180.0h (4320.0 stored)), `RNAM` pairing identical to Skyrim, typed-raw `HNAM` (hours-shaped float, node-reset candidate — the runtime does not gate on it) + `MNAM` tail; the `AHEL` producer landed at the conversation-open surfaces (activation greeting + force-greet, `OnStoryHello`'s L1/R1/R2); every large FO4 pool is fn-576-gated (corpus-checked full-path reachability), so the pool-cycling gate runs on the fully-reachable `SuperMutantConversationQuests` — faction-crafted R1/R2 through the Phase-2 run-on, faction-negative refused, seeded cycling across the pool (`fo4_radiant_pool_cycles_on_real_content`), with the `story_manager_fo4_dialect_floor` census floor. Design: [`story-manager.md`](docs/engine/story-manager.md). **Shipped (2026-10-07):** the dialogue greeting / Random-SayOnce-Goodbye / force-greet layers (#5367 — generic-greeting fallback opens quest-less conversations, the line-lifetime flags select/persist/close on, `PKDD` force-greet walks and opens without activation; live-gated by [`dt1-dialogue-layers.sh`](docs/smoke-tests/dt1-dialogue-layers.sh); design: [`dialogue-trees.md`](docs/engine/dialogue-trees.md)). **Shipped (2026-10-08):** dialogue voice, #5367 Phase V — per-line voice playback on the FO3/FNV path: `sound\voice\<plugin>\<voice-type>\<quest>_<topic>_<formid>_<n>.ogg` resolved through the NPC's VTCK + the owning quest/topic EDIDs (INFO records carry none of their own), `Fallout - Voices1.bsa` opened through the FNV sounds profile (its first consumer), segments scheduled sequentially through kira with the voice duration driving the Phase-L Goodbye close; dt1's voice leg gates it (fresh-boot greeting = 1 segment / 5.0 s in `maleuniquedocmitchell`). Skyrim+ `.fuz` (FUZE + raw lip + WMA v2) followed with #5912. **Shipped (2026-10-08):** the Skyrim force-greet dialect — `PackRecord::force_greet` resolves both authored shapes (FO3/FNV procedure-15 `PKDD`; Skyrim's `ForceGreet` tree leaf with its `Topic` data input, census 339 packs (5 own-tree + 334 template instances), >=320 own-topic instances and >=17 generic, pinned by `force_greet_skyrim_tree_dialect_floor` in `parse_real_esm.rs`), `dialogue.forcegreet` installs either, and `dt2-skyrim-forcegreet.sh` gates the topic resolution arms and the activation-less DialogueGenericHello open. **Shipped (2026-10-30):** the Story Manager's remaining node semantics and its largest producer. A quest node honors *Num quests to run* (`DNAM 0x40000` + `MNAM`) and *Max concurrent quests* (`XNAM`; a corpus census over Skyrim, FO4 and Starfield found the box set on exactly the nodes that author an `MNAM`). `ADIA`, the Actor Dialogue Event, gates 786 of Skyrim's and 298 of FO4's SM-started quests (the ambient NPC conversation scenes) and had no producer: `systems/random_conversation.rs` now runs the CK's rules (the `PKDT` *Random conversations* interrupt flag, Sandbox/Guard/Patrol/Eat initiators, social radius, chance and timers from the game settings, same-pair cooldown, no actors in a running scene) and was live-gated on Skyrim Whiterun, where an `ADIA` started `DialogueGenericSceneSpecial01` and its scene played to *Finished*. A successful roll holds the pair as the CK's interrupt behavior: packages suspended, the initiator walks to `iAISocialDistanceToTriggerEvent`, the partner stops and faces it, the event is raised on arrival, and the hold ends with the scene (or after `fAISocialTimerToWaitForEvent` when none starts). `LEVL`, `ASSU`, `AIPL` (container `R2`), `SKIL`, `JAIL`, `CHRR`, `REMP`, `CAST`, `CRFT` and FO4's `LCLD` joined `KILL`/`CLOC`/`AHEL`/`SCPT`, each carrying the slots the real quests under it read (censused, not assumed). The native dialogue page now names its speaker. Three producers needed gameplay the engine lacked, built for them: an inventory **Drop** action (a created reference at the player's feet, `REMP` raised when it spawns; live-gated by `m43-item-drop.sh`), a caster on `cast_spell` (`CAST`), and **crafting** — Skyrim `COBJ` recipes, `FURN` bench keywords, a "Craft" interaction and a native crafting page, `CRFT` with the bench in `R1` (live-gated by `m43-crafting.sh`: leather strips at the nearest Whiterun bench started `WICraftItem01`). The earlier open list was stale in four places: Skyrim `.fuz` voice (#5912, through the host's optional `ffmpeg`), the `SCPT` producer (the `SendStoryEvent` native), location run-on conditions (`GetEventData` `L1`/`L2`, location subjects), and created-object spawning (both halves of the alias fill) all shipped; FO4's 554 reference-collection aliases are all script-filled, which the collection runtime covers (Starfield's 1,824 condition-filled ones are outside the supported titles). **Shipped after the close (2026-10-30), from the supplied sources:** node-level `HNAM` reset windows (inferred from xEdit's name and a corpus census; no in-game timing test) and the *complex scene* flag (a placed `ComplexSceneMarker` holds back random conversations). **Left to the milestones that own the gameplay (recorded so they are found; M43 closed without them):** (`DEAD` and the natural `AHEL` shipped 2026-10-30: `DEAD` reuses the hostility pass's sight test, as no source gives a corpse-discovery distance), `ARRT`/`ESJA` shipped as the `Faction.SendPlayerToJail` producer and the jail-escape check (escape bounty and guard-initiated arrest not modelled), `NVPE` shipped as the `TeachWord`/`UnlockWord` producer (shouting itself is not modelled), and FO4's six events (`AOBJ`, `HACK`, `OAAT`, `TMEE`, `LOCK`, `IRON`: their slots are read from the game's `Quest.pex`, and all six shipped 2026-10-30 — `AOBJ` is the attraction system, not the workshop; `HACK` hacks a locked terminal, `TMEE` blasts placed proximity mines; `LOCK`, `IRON` and `OAAT` shipped 2026-10-30, the first two as engine-policy lockpicking and aim states) — 9 Skyrim and 37 FO4 quests against 786 + 298 for `ADIA`; perk-improved crafting yields (they act on improving an item — improving, with Arcane Blacksmith and the material perks, shipped 2026-10-30 alongside crafting's own Smithing XP); `FNAM` (xEdit declares it unknown; bit 2 is built as an inferred per-link *Shares Event* at the user's direction, unverified against the original engine); the dialogue page's speaking cue, subtitle emphasis, numbered replies and said-markers shipped 2026-10-30 ([`dialogue-trees.md`](docs/engine/dialogue-trees.md) §3); menu restyle stays M48. Design: [`story-manager.md`](docs/engine/story-manager.md) §6.4. | M24.2, M41, M47.1 |
| #6350 | VATS + Action Points (FNV/FO3 first) | **Phases 1–3 shipped (2026-10-25):** GMST-by-load-order resolution, BPTD limb tables, WEAP AP cost and base to-hit, `VatsModel` (every number load-order GMST → compiled-in default), the live ActionPoints pool with regen, the mode machine with world freeze, the targeting scan and the AP-gated queue/confirm driven by `vats.*` (`docs/smoke-tests/vats-targeting.sh`). **Menu (#6648):** Fallout 3 and New Vegas open the installed VATS document. The menu uses the targeting scan and AP queue, with a screen-space marker at the selected part. The shared scripted body-part highlight awaits Phase 0. **Playback and camera (#6647, 2026-12-04):** the queue plays back attack by attack on authored camera paths with shot time scales and automatic bursts; the camera rules are engine choices, not yet checked live on Fallout 3. **Open:** limb condition damage (no hit lowers a limb, VATS-LIMB-004 / -007), the rest of #6647's acceptance, Concentrated Fire's group reading (the perk itself prices repeat shots at one part, #6422), the captured to-hit ground truth (#6403, carried by #6644), FO4's slow-motion lane. Capture: `charal-fnv-fo3-ruleset.md`. [VATS PRD](docs/prd/vats.md) ACTIVE 2026-11-03, phases #6644–#6650. | M42, CHARAL |
| M46 | Full plugin loading | Discover, sort, merge, and resolve conflicts across the full load order. Builds on M46.0 (CLI wiring), the `plugin/resolver.rs` DAG, and the parallel per-plugin walk (#3813). Phase 1 of the [Legacy Mod Compatibility PRD](docs/prd/legacy-mod-compatibility.md), ACTIVE 2026-11-03, tracking #6664 (Phase 1: #6670). **MCM host** (LMC-UI-002, Phase 3 #6672, [design](docs/engine/mcm-host.md), 2026-11-23): SkyUI config scripts run on an engine `SKI_ConfigBase`, MCM Helper menus (pages, profile-scoped settings, hotkeys) and Fallout 4 MCM menus (found by their config folders, with F4SE external events) all show on a native Mod Configuration page reached from the pause menu; New Vegas MCM is designed (engine stand-in, NVSE string variables) and waits on the MCM Guide and NVSE-compiled plugins to derive its byte forms. No live run against a real MCM mod yet. | M24.2, M46.0 |
| M48 | UI integration | **Shipped:** the Scaleform host bridge — Skyrim/SkyUI 143-method catalog, the FO4 `BGSCodeObj` 269-method catalog with a generated AVM2 adapter, and an archive-backed navigator (`--menu … --menu-archive …`). The MenuXml crate (FOLD evaluator, layout, CPU raster) drives the Oblivion HUD (M48.4) and FO3/FNV through a game-agnostic profile (M48.5). `--hud` runs the vanilla Skyrim (M48.6) and FO4 (M48.7) `hudmenu.swf` transparently over the world, with a smoke per route. Starfield's `hudmenu.swf` now parses through a PlaceObject3 dialect shim (#4470); its profile and catalog are not built. **Phase 1 (#6653):** one menu registry, built from the Phase 0 per-game tables, answers ObScript `MenuMode` / `Begin MenuMode`, Papyrus `Utility.IsInMenuMode` and `UI.IsMenuOpen` alike and drives the pause and the input owner; native pages register under their game menus' names; `UiManager` is a stack of movies composited in order on one wgpu device and re-rendered on resize; `ui.menus` / `ui.open` / `ui.close` (gate `m48-menu-stack.sh`). **Phase 2 (#6661):** a path service (injected AVM1 and AVM2 adapters; get / set / call by dotted path, typed absent results, queue-or-refuse) feeds the vanilla HUDs. **HUD meter liveness:** Skyrim health / magicka / stamina **live** and compass **live**; Fallout 4 health and AP **live**, compass **live** (#7036: the widget has no ActionScript, so the engine attaches the movie's direction markers through the path service's AVM2 attach and places them by `Fallout4.exe`'s `HUDCompass` rule). Gates `m48-skyrim-hud-meters.sh`, `m48-fo4-hud-meters.sh`, `m48-fo4-hud-compass.sh`. **Phase 3, host behaviour (#6665):** every Skyrim and Fallout 4 catalog method carries Phase 0's class (GUI-HOST-001); calls are classed live and H3 / H4 reported once per (menu, method), `ui.host` (GUI-OPS-002). **Host behaviour coverage, Skyrim:** 143 methods, targets H1 77 / H2 34 / H3 32; at run time H2 has 25 realized rows, and H1 coverage is not measured per game. The dialogue movie and message box register H1 handlers; a headless run on 2026-11-27 saw one H1 call on the dialogue movie after one click (`ui.host`; the HUD showed 2 placeholder calls, 0 unserved). **Phase 3, fonts and text (#6665):** Skyrim font classes resolve through `fontconfig.txt` for the game-text language (GUI-FONT-001/002); bundled Noto Sans (OFL) is the fallback (GUI-FONT-003), so Fallout 4 HUD text draws; `$` keys translate through a patched, vendored `ruffle_core` (GUI-FONT-004, `third_party/ruffle`). **Phase 3, script-opened menus (#6665):** script menu requests resolve to the inventory's game-facing names and report S4 with their fallback (GUI-EVT-003). **Phase 3, MenuXml input (#6665):** FO3 / FNV menu documents take pointer and keyboard input through `UiInputEvent` (hit targets, activations, `menu_xml_input`; GUI-XML-001…003), `<hotrect>` and `io()` fixed; the corpus exit tests pass; the first live non-HUD MenuXml surface is the FNV dialogue document (Phase 4). **Phase 4, dialogue on the game's own surfaces (#6666, GUI-PAGE-004, Q1):** Skyrim conversations run on `interface\dialoguemenu.swf` (S1), fed and served by `scaleform_dialogue`, dt2 Phase P; New Vegas conversations run on `menus\dialog\dialog_menu.xml` (S2), fed by `menuxml_dialogue` with pointer input, dt1 Phase P — bringing it up fixed MenuXml `visible` propagation, the `.fnt` kerning / ascent fields, `globals()` and measured text sizes. **Phase 4, native page labels (GUI-PAGE-005):** the native pages draw the load order's words through `UiLabels` (string `GMST`s; Skyrim 39 of 57, New Vegas 0 because its defaults sit in the packed executable), every page is checked against `native-page-strings.tsv` by a per-page test, and #6825's residues are fixed (currency word, vitals colour by actor value, no `Form ID` row, save/load diagnostics off the HUD). **Phase 4, GUI-PAGE-006:** the HUD and native pages moved out of the operator overlay crate into `byroredux-native-ui` (`PageSnapshot` / `PageOutputs`, nested as `game` in the overlay's snapshot); the overlay crate still hosts the shared egui frame. **Phase 4, script message boxes (Q1):** the script message box opens on Skyrim's `interface\messagebox.swf` (S1, `scaleform_messagebox`, `buttonPress` served) and New Vegas's `menus\message_menu.xml` (S2, `menuxml_message`), the native page kept as fallback; the dialogue and message box surfaces share `MenuDocument` / `movie_calls`. **Menu surface coverage** (PRD §8, `ui.coverage`): Skyrim SE 28 of 46, New Vegas 18 of 49, in the [compatibility matrix](#compatibility-matrix); the unfed S1 / S2 menus are #7042. **Phase 6, font classes (#6668):** the classes Fallout 4's movies name on their text fields draw from its `fontconfig.txt` libraries (GUI-FONT-001). **Phase 6, first slice (#6668):** Fallout 4 Papyrus `RegisterForMenuOpenCloseEvent` / `OnMenuOpenCloseEvent` run off the registry's openings and closings (GUI-EVT-001/002; saved, v134); **Phase 5 (#6667):** `ShowRaceMenu` opens the race menu and Fallout 4's appearance modes lower (`Effect::ShowAppearanceMenu`, saved, v135); `Message.Show()` is latent, so a script waits on its box's answer. The A8 gate waits on its fixture's `ShowSPECIALMenu` (Phase 3). **Open:** method behaviour and `_global.gfx` stubs, font fidelity, the HUD's draw rule under a modal (runtime-measured), and Papyrus/ECS ↔ UI callbacks. Design: [`ui.md`](docs/engine/ui.md). [Game UI Integration PRD](docs/prd/game-ui-integration.md) ACTIVE 2026-11-03, tracking #6641. | R4, M48.4, M48.6 |
| M65 | Sneak and detection | **Phases 0–6 done (2026-11-15)**, follow-ups open ([Sneak and Detection PRD](docs/prd/sneak-and-detection.md), SHIPPED 2026-11-19, every phase exit re-checked; tracking #6908, phases #6909–#6915). Phase 0 done 2026-11-15 ([design](docs/engine/sneak-detection.md)): settings census on four masters and three executables; verify items closed 12 / 23, the rest on #6935–#6937. Phase 1 done 2026-11-15 (#6910): the stance on Left Ctrl on every game, `IsSneaking` / Papyrus `IsSneaking` / `StartSneaking`, `stealth.sneak`, the per-game stance speed (`fMoveSneakMult`, Skyrim / FO4 `MOVT`), saved at `FORMAT_MAJOR` 130; the lower camera is #7769. Phase 2 done 2026-11-15 (#6911): the FO3 / FNV detection tick (each detector on its own `fDetectionTimerSetting` timer, the `Fallout3.exe` formula over the load order's settings, view cone, CPU light level, weapon `VNAM` and detection-event sound, levels Seen / Lost and the alert state), `stealth.status`, and every consumer of awareness of the player on the level; consumers on the level 100 %; gate `docs/smoke-tests/m65-stealth-detection.sh`. Phase 3 done 2026-11-15 (#6912): sneak attacks on melee, projectile and VATS strikes (FO3 / FNV: a critical, ×5 melee / ×2 ranged), Silent Running, and Robotics Expert live; sneak-gated perks fireable: FO3 1 / 3, FNV 1 / 5 (the Cannibal family and Mister Sandman wait on V17, #6937); gate `docs/smoke-tests/m65-robotics-expert.sh`. Phase 4 done 2026-11-15 (#6913): the detection indicator on the native HUD for every game, with `Fallout3.exe`'s meter decision decoded (V20 for FO3 / FNV; the other games' tables provisional, never observed in a running original), the vanilla FO3 / FNV `sneak_nif` text and Oblivion's reticle eye on the MenuXml HUDs, Starfield's Stealth-skill gate, and `SetNotShowOnStealthMeter` saved at `FORMAT_MAJOR` 131; scenario 9 is a `cargo test` per game, and the detection gate checks the label live. Phase 5 done 2026-11-15 (#6914): Wave 2 decoded from the executables (V10–V12, V15, V18) and built: Oblivion's CS formula and Seen / Noticed / Lost levels, Skyrim's `SkyrimSE.exe` formula with stealth points, both games' sneak attacks (Oblivion's mastery ladder, Skyrim's class table through entry 18), Skyrim entry points 15, 18, 47, 48 and 57 Consumed, and the player body's sneak walk / idle on FO3, FNV, Oblivion and Skyrim; formula coverage 4 / 4 sourced rows (FO3, FNV, Oblivion, Skyrim; FO4 and Starfield then kept the sight test, Q2); verify items closed 17 / 23. Live Skyrim reads values and levels in Riverwood; live Oblivion reads them in Anvil's Count's Arms (Seen at 100 beside a patron, Lost behind cover) since its `AIDT` decodes (#6995), with the skill terms at 0 until Oblivion has actor values. Phase 6 done 2026-11-15 (#6915): Fallout 4 and Starfield detect by the actor-to-actor sight test per Q2, formula coverage 0 for both; `Fallout4.exe` turned out readable, with its own model (split sound / visual stealth points, cover, visibility), so its decode is #6996 (closed) and Starfield's is #7046. Fallout 4's row built 2026-11-16 (#6996): `Fallout4.exe`'s sound and visual values, visual range and line-of-sight reach, stealth points split by sense, the Gun / Grenade / Mine sneak classes, and entry points 15, 18, 47, 48 and 57 Consumed; A2 transcription and A3 census pass (93 settings, 33 authored); formula coverage 5 / 6 rows. Starfield's row built 2026-11-18 (#7046): `Starfield.exe`'s settings read from its per-setting initializers, its pair (Fallout 4's model in metres with an ambient-sound term and a sprint tier), line-of-sight reach and visual range, stealth points over its own defaults; A2 transcription and A3 census pass (101 settings, 52 authored); formula coverage 6 / 6 rows, with the ambient sound class, the sky factor and the combat falloff set neutral. #6935 closed 2026-12-05 on recorded evidence (V1, V3, V4, V20 and V23 not checked in a running original). Open follow-ups: the lower sneak camera #7769, Oblivion's cone #6936, the Cannibal / Sandman commands #6937, Oblivion actor values and disposition #6995 ([Oblivion Actor Values PRD](docs/prd/oblivion-actor-values.md), SHIPPED 2026-11-19; tracking #7007, phases #7008–#7011). MenuXml FNV glyphs (#6994) fixed `d783d176d`. The player's sneak stance and `IsSneaking`; one detection tick computing each nearby detector's level toward the player by its game's own sourced formula and load-order settings (Wave 1 FO3 / FNV, Wave 2 Oblivion / Skyrim, then Fallout 4 from `Fallout4.exe` and Starfield from `Starfield.exe`); crime witnesses, hostility, guard rush, flee and the detection conditions reading that level; sneak attacks; the sneak-gated FO3 / FNV *Activate* perks; the HUD indicator. Metrics (consumers on the level, formula coverage, settings resolved, sneak-gated perks fireable, verify items closed) are published here as phases exit. | M41, M42, M24.2 |
| M66 | Door runtime | **Active** ([Door Runtime PRD](docs/prd/door-runtime.md), #7057). Authored in-cell sequences, lock and key checks, sounds, saved state and `door.state` are wired. The snap fallback, controller passage and obstructed close remain in [Phase 1](docs/engine/door-runtime.md#5-phase-1-status-7059) (#7059), with original-game evidence gaps under #7062. **Metrics** (PRD §8). Sequence bases: Oblivion 135 / 204, Fallout 3 134 / 146, Fallout New Vegas 109 / 137, Skyrim SE 92 / 99, Fallout 4 161 / 164. Starfield has a census of 235 bases across 6,298 placements. [Census](docs/engine/door-runtime.md#1-census-how-in-cell-doors-move). `door-runtime.sh` opened 1 / 1 unlocked doors in Oblivion, Fallout New Vegas, Skyrim SE and Fallout 4. The Moth door also opened for its key's carrier. [Skyrim SE and Fallout 4 results](docs/engine/door-runtime.md#6-skyrim-and-fallout-4-verification). AIP-DOOR-002…006 cover the actor's passage and the Oblivion Find gate. | M28.5, M44, M47.2 |
| #7654 | Crafting support | **Active 2026-11-30** ([Crafting Support PRD](docs/prd/crafting-support.md), tracking #7654, phases #7655–#7659). One transaction for station crafting across vanilla, DLC and mod content, delivered in waves: Skyrim regression and Fallout New Vegas, then Fallout 3 schematics, Fallout 4 components and equipment, and Starfield research (Fallout 76 is out of scope: it depends on online servers). **Phase 0 closed 2026-12-01** ([design](docs/engine/crafting.md), [corpus](docs/engine/crafting-corpus.md)): the census, per-title gates and reward table are checked in; the open verify items needing a retail trace are #7661, #7662, #7664, #7665 and #7670. **Phase 1 in progress (#7656), slice 1 landed 2026-12-01:** the Skyrim path is now plan, preview, confirm with an atomic apply, one-shot tickets, an indexed station query, a cached page snapshot and a catalog kept across cell loads; **slice 2a landed 2026-12-01:** New Vegas `RCPE` / `RCCT` parse as typed records and translate to the shared recipe (every output row, skill and level as a block, conditions as a hide, `Items Crafted`), with the transaction handling category stations and multi-output plans; **slice 2b landed 2026-12-01:** a bench script's `ShowRecipeMenu <category>` opens the crafting page at that bench, and `crafting-fnv.sh` is armed and passing live; **Slices 3–15 landed 2026-12-05:** `WBDT` station kind, blocking on unreadable conditions, preview and confirm with the blocking reason, mod-wins fixtures, preflight's crafting section, save/load, the vanilla Skyrim cases and Dead Money's vending machine in the live gate. #7656 stays open on one item: whether the New Vegas recipe menu offers a quantity (CRFT-UI-002). The retail traces are #7760–#7766. **Phase 2 (#7657) landed 2026-12-06:** Fallout 3's seven schematic branches are catalog recipes read from the workbench script, the crafting transaction makes the exchange once (the script keeps its menu, sound, stat and achievement), a mod's schematic override or addition wins and survives a save and a load that moves its index, and `crafting-fo3.sh` is armed and passing live (tiers, conditions, the stat, achievement 40, a reload). **Phase 3 (#7658) landed and closed 2026-12-06:** the Fallout 4 `FURN` `WBDT` Bench Type is indexed, so the weapons and armor workbenches list the modifications the selected copy takes (a stack is split first, a swap returns the replaced mod's loose item, `ModdedItemHasKeyword` is a modeled condition, installed mods are saved), and `crafting-fo4.sh` is armed and passing live (stove, 10mm and leather chest piece, the stats, the ledger shortfall, save and load); the junk and surplus ledger (interim rule, [#7664](https://github.com/matiaszanolli/ByroRedux/issues/7664)) spends loose components first, then whole junk items, and returns the surplus loose; a chemlab or stove exchange raises `Chems Crafted` or `Food Cooked`, a modification raises `Weapons Improved` or `Armor Improved`; and a Fallout 4 mod's recipe override, replaced loose item and deleted recipe win and its installed modifications survive a save and load that shifts the load order (engine fixtures). A weapon's Attack Damage and an armor piece's Weight follow its installed modifications (summed MUL+ADD rows, a community-level rule; any other row leaves the authored value). Not built: the power-armor and robot benches, every other modification stat effect ([#7788](https://github.com/matiaszanolli/ByroRedux/issues/7788)), and a modified item's appearance (a declared gap, [corpus §6](docs/engine/crafting-corpus.md)). **Metrics** (PRD §8; [corpus §11](docs/engine/crafting-corpus.md#11-acceptance-routes-and-the-measurement-baseline); Ryzen 9 7950X / RTX 4070 Ti, release build, `2daee241f`): at the Skyrim forge (158 candidates) and the New Vegas reloading bench (37), p95 over three runs of 2 000 samples is at most 137 µs cold, 147 µs after one change and 14 µs idle (ceiling 4 ms, Q4); zero evaluations on idle queries; one catalog build per load order; building the catalog takes under 3 ms and about 1 MB. Before slice 1 the query examined all 592 Skyrim recipes and an open page re-evaluated every frame. | M43, M45, M46, M47.3, M48 |

#### Tier 8 — Visual fidelity stretch (post-Tier-4 horizon)

Make existing content look as good as it can: beauty only, with pure-performance work in Tier 11. Each entry builds on the RT investment
rather than adding a parallel pipeline — volumetric and hair shadows are RT,
SSS can be RT-traced, and decals take part in GI. Sequencing is impact-first:
M55 (volumetrics) and M59 (decals and material layering) change every
existing cell. M56/M57 (SSS, hair) render onto the NPCs M41 now spawns. M51
(PT reference) and M-LIGHT top off the pipeline. M54 starts on engine-owned scenes
against a float-average target and needs M51's reference for its exit only
([PRD](docs/prd/neural-denoiser.md)). M55's fog slice and M58's bloom slice have
shipped; the rest of the tier has no active work.

| #        | Milestone                          | Scope                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | Depends on              |
|----------|------------------------------------|----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|-------------------------|
| M55      | Volumetric lighting                | God rays / light shafts via single-scattering volumetric integration in a frustum-aligned 3D froxel texture, RT-shadowed (no shadow-map cascade hack — we already have RT visibility). Exponential height fog with per-cell density driven by REGN region records and weather state. The cinematic moment Bethesda interiors most lack — sunlight through Megaton's church windows, dust motes in Doc Mitchell's hallway, fog rolling off WastelandNV grass at dusk. Reference: Hillaire (Frostbite, SIGGRAPH 2015) Frostbite volumetrics. **Fog slice shipped 2026-07-26→08-01 (Session 62):** procedural froxel-grid fog with temporal reprojection, clustered local fog volumes, authored CELL/WTHR extinction/chromaticity/coverage. **Emissive media became a transported combustion solver (Session 69, 2026-08-17→18, `2325c1de`..`348f4cd0`):** fire and smoke are one soot material advected around solid geometry, with first-order fuel/oxidizer reaction chemistry, fuel-rich soot yield and hot-lean oxidation, self-shadowing, spectral scattering, transported overpressure and restored vorticity. Rates, yields and temperatures are canonical constants in `crates/core/src/combustion.rs`, mirrored into GLSL through the generated shader-constant path; `FogProfile` acts as a solver emitter preset with no game or authoring-provenance branch. Surface illumination is reduced from the transported field (`append_combustion_surface_lights`), replacing the deleted analytic-primitive `render/fire_lights.rs` — see Known Issues for the visual check this still owes. Spec: [docs/engine/procedural-volumetric-fog.md](docs/engine/procedural-volumetric-fog.md). Interior godrays and sky apertures landed as a vertical slice (`0572bfd5a`, [`interior-godrays-status.md`](docs/engine/interior-godrays-status.md)). The remaining M55 work runs under the [Volumetric Lighting PRD](docs/prd/volumetric-lighting.md) (#6729): **Phase 0** (census, baselines) and **Phase 1** (2026-11-08) are done: region weather resolves per cell from the `REGN` Weather tables (override Priority with the CK tie rule, non-override tables merged; interior sky-from-region on Skyrim / FO4), covering Oblivion 8,476 of 8,533 cells a Weather-bearing region polygon covers, FO3 3,068 of 3,068, FNV 1,595 of 1,595, Skyrim 7,756 of 7,760 and FO4 3,911 of 3,920; the authored fog power enters the ramp fit (so clear-weather exterior haze is about 4.6x thicker on FNV / Skyrim); the FO4 / FO76 height-fog tail and the Skyrim SE `VOLI` / FO4 `GDRY` god-ray records are decoded (the god-ray records decode but feed nothing, per PRD Q8; which decoded fog fields are consumed is in the [field disposition table](docs/engine/procedural-volumetric-fog.md#fog-and-god-ray-field-disposition-vlm-hf-009)). Exterior shafts (Phase 2) and interior coverage (Phase 3) are partly landed. **Exterior shafts** at `c71d3d0d6` (2026-12-13, [re-run record](docs/engine/procedural-volumetric-fog.md#exterior-shafts-re-run-with-a-new-oblivion-view-2026-12-13-6726)): low-sun shaft contrast (floor 0.05) is FNV 0.1090, FO3 0.1351, Oblivion 0.2861 (new, temporary view), Skyrim SE 0.2333 and FO4 0.1539; shaft range passes at the gated 90 m on the default 128 m grid (0.0731). **A9 interior matrix** on clean build `090381767` passed direct entry and door return, respectively, on New Vegas 8/8 and 8/8, Fallout 4 7/7 and 7/7, Oblivion 4/4 and 2/2, Fallout 3 1/1 and 1/1, and Skyrim 1/1 and 1/1. Oblivion's two direct-only controls have inapplicable door rows. Skyrim's Abandoned Shack is the reported open gap. The totals include the frozen NCR direct check and live Trinity door repeat. [A9 measurements](docs/audits/M55_LIGHTING_GATES_2026-11-15.md#a9-clean-build-interior-matrix-2026-11-29). The three Nellis hangars in those New Vegas counts passed on marked planes that `c119c39c8` (2026-12-08) removed; the live A9 rule cannot see the shaft that replaced them (local-light drift outweighs it). Under the owner's Q21 decision (2026-12-16) they are measured frozen on the direct route from searched poses, with an inapplicable door row, and pass that way (6.40, 1.86 and 99.56 %; [record](docs/engine/interior-shaft-openings.md#a9-on-the-nellis-hangars-frozen-with-a-pose-search-prd-q21-2026-12-16-6727), #6727). A10 passes at HEAD. **A9 re-run on one commit since Q21** (`b36be2a8c`, 2026-12-24, copied binaries, New Vegas from the vanilla view; [results](docs/audits/M55_LIGHTING_GATES_2026-11-15.md#a9-interior-matrix-on-one-commit-since-q21-2026-12-24-6727)): direct entry and door return, respectively, scored New Vegas 8/8 and 5/5, Fallout 4 7/7 and 7/7, Oblivion 4/4 and 2/2, Fallout 3 1/1 and 1/1, and Skyrim 0/1 and 1/1, with A10 passing on the same binary. Skyrim's sealed control `HillgrundsTomb01` fails the direct route (0.19 %, and 0.24 % on a repeat; the cause is repeat noise from the cell's flame volumes, which the gate's noise estimate does not bound; it passes through the door). On 2026-12-25 the owner adopted the largest coherent blob at 0.08 % as the gate: [replayed through it](docs/audits/M55_LIGHTING_GATES_2026-11-15.md#the-blob-count-adopted-2026-12-25), the same captures score 21/21 direct and 16/16 door rows (a replay, not a new run). The [Nellis geometry inventory](docs/engine/interior-shaft-openings.md#nellis-hangar-aperture-geometry-2026-11-29) covers all 96 marked apertures. Each hangar has 15 oblique candidates through the interior shell. **Live beam converter coverage, base and DLC** (converted / placed beam references, 2026-12-25): Oblivion 1,201/1,308, Fallout 3 8,505/8,706, New Vegas 3,920/4,142, Skyrim SE 0/9, Fallout 4 2,550/3,338 (2,436/2,436 without disabled or enable-parented placements) and Starfield 0/1. [Breakdown](docs/engine/interior-shaft-openings.md#live-beam-converter-coverage-base-and-dlc-2026-12-25). Aerial perspective (Phase 4) is partly landed: the air fade through SKYAL's `sky_air_terms` and the grid/tail seam gate (A6, 2.5-level tolerance per PRD Q11) pass, but its exit is not met, because the VLM-AP-001 ridge sweep and the modern-parity metric are unmeasured (the [parity checklist](docs/prd/volumetric-lighting.md#81-modern-parity-checklist) exists; no item is scored). **PRD metrics not yet published here:** profile field coverage as the PRD's ratio and modern parity; per-pass milliseconds are in the fog design's [measurement table](docs/engine/procedural-volumetric-fog.md#measurement-table). | M34, M44 (REGN parsing) |
| M59      | Material & decal layering          | Decal projection (blood splatters, bullet holes, footprints in dust, water puddles, scorch marks), micro-detail normal maps (concrete, fabric, metal grain, leather pores), anisotropic specular (brushed metal, hair, satin, vinyl). **POM slice shipped 2026-07-29:** authored-tangent primary POM, adaptive layer budgets, and height-displaced material UVs at reflection / GI / refraction / water / material-aware shadow hits; BVH silhouettes remain undisplaced. RT decals participate in GI — Bethesda decals never have. Material slot extensions to `GpuMaterial` only; the R1 promise holds (no DrawCommand or shader-lockstep growth). | R1                      |
| M61      | Wet-surface & storm-accumulation system | A "wet" state on actors/clothing/static geometry driven by water contact (rain volumes, submersion, splashes, footprints exiting a WATAL water plane) that darkens albedo and boosts specular/fresnel toward a thin-film reflective/refractive look, with a drying-over-time falloff. **Extension (2026-08-03):** procedural snow buildup during storms — an accumulation state (ground, roofs, static geometry) that grows while the active WTHR is snow-classified and settles/melts otherwise, sharing the same per-surface weather-contact state machine as wet (rain → wet, snow → accumulating coverage) rather than a parallel system. Triggered off WTHR's `classification` byte (Clear/Cloudy/Rain/Snow, DATA byte 11 — parsed since #538/#543 but with no downstream consumer today). **Extension (2026-08-03):** Fallout radstorms accumulate a third, darker grime/ash coating by the same mechanism. Open research question before scoping: `classification` is only a 4-value Clear/Cloudy/Rain/Snow bitmask (`WTHR_PLEASANT/CLOUDY/RAINY/SNOW`) with no dedicated radstorm bit, so the real per-record signal that distinguishes a radstorm WTHR from ordinary rain (EDID convention? an associated ash/particulate FormID? a script-side trigger outside WTHR entirely?) hasn't been identified yet — needs the same kind of source verification `resolve_water_material`'s EDID-substring `WaterKind` heuristic went through, not a guess. No scoping done yet — surfaced while wiring #2240 (WATR wave params); needs its own design doc before work starts, sized like M59's material-slot approach (`GpuMaterial` extension, no `DrawCommand`/shader-lockstep growth) rather than a new render pass. Depends on WATAL's water-plane contact geometry existing to detect "touched by water" in the first place. | M59, WATAL              |
| M58      | Reference-quality post-process     | Kawase-blur bloom (5-pass dual filter, ~2 ms total), scatter-as-gather DOF for cinematic mode, per-object motion blur reusing existing motion vectors, color grading via 3D LUT (per-cell-type mood — interior warm, exterior cool, irradiated green), AgX or Tony McMapface tone mapping selectable alongside ACES, optional vignette / film grain. Single compute dispatch chain layered onto the existing composite pass; no extra render-pass churn. **Bloom slice shipped Session 33 (`33f48b5`):** separable box-filter downsample/upsample pyramid (`bloom_downsample.comp` / `bloom_upsample.comp`) applied to scene HDR after composite (`bloom_apply.comp`); the Kawase/Jimenez dual-filter upgrade and the DOF, motion-blur, LUT-grading and tone-map-selection scope all remain open. | —                       |
| M56      | Subsurface scattering              | Burley normalized SSS (preferred) or screen-space SSS for skin / wax / fruit / soft organic materials. M41's NPCs become visibly human only once skin gets SSS — flat Lambert reads as plastic. Eyes get cornea refraction + caustic (existing M22 caustic compute path is reused, not duplicated). Optional RT-traced SSS variant for closeup actors in cinematic mode.                                                                                                                                       | M41, R1                 |
| M57      | Hair / fur shading                 | One hair system for every game ([PRD](docs/prd/hair-shading.md), active 2026-12-05, #7773): classify from game data, derive the missing card inputs, Marschner R / TT / TRT lighting (Karis-style approximation, Chiang as the offline reference), solid core with a soft fringe, fractional RT hair shadows. Phase 0 closed (#7774); Phase 1 closed 2026-12-07 (#7775): hair is classed on the canonical material and shown in two debug views, still lit by the surface lobe ([census](docs/engine/hair-shading.md#phase-1-class-and-views-2026-12-07)). Phase 2, edges and shadows, is #7776. Bethesda-vintage hair plate meshes look like clay under standard PBR; correct hair shading is the difference between "T-pose mannequin" and "T-pose person." Pairs naturally with M56 — face closeups need both.                                                                                                                                          | M41                     |
| M-LIGHT  | Reference-quality lighting         | Soft penumbrae from filtered RT visibility, contact shadows, time-of-day and weather-driven sky IBL, and multi-bounce diffuse GI. [PRD](docs/prd/reference-lighting.md) active since 2026-11-02. Phases 0–4 and 4b closed. See [Lighting fidelity](#lighting-fidelity-m-light-prd) for the measured gates. | M51 exporter and EXR writer for phase entry; [RCG PRD](docs/prd/radiance-cache-gi-coverage.md) radiance cache (#7069) for the GI exit |
| M-CLOUD  | Cloud styles                       | Credible clouds that change shape, with types chosen by weather and a profile per worldspace. [PRD](docs/prd/cloud-styles.md), active 2026-12-08, #7938; Phase 0 closed 2026-12-08 (#7939); Phase 1's cumulus shape, motion, lighting and the type axis (a cloud-state field, `sky.cloud_type` override) are in; the exit capture sheet awaits the owner, #7940 open. |
| M51      | Path tracing reference mode        | Full PT (no rasterized fallback), ReSTIR-PT spatiotemporal reservoirs, SHARC radiance cache for diffuse, optional NRC neural radiance cache. Reference mode for screenshots / cinematics; demonstrates "RT-first" wasn't a positioning claim. References: Bitterli et al. (ReSTIR PT, 2022), Pharr et al. (SHARC, 2024). Reuses existing reservoir + denoiser plumbing from M31.5 / M37. **Built for M-LIGHT (2026-11-02):** the scene-linear EXR capture (#6597) and the Cornell → Mitsuba 3 exporter (#6600, Phase 1a scope); [PRD](docs/prd/path-tracing-reference-mode.md) PROPOSED.                                                                                                                       | M37, M37.3              |
| M54      | Neural denoiser                    | Small NN (~1–2 MB weights) replaces SVGF spatial filter for indirect lighting, trained offline on engine-owned scenes. Targets visual parity + 30% runtime. References: NRD-NN, Intel Open Image Denoise GPU. Implementable as a Vulkan compute pass; no proprietary SDK dependency. At PT scales (M51) it stops being a perf optimisation and becomes a quality multiplier. [PRD](docs/prd/neural-denoiser.md) approved 2026-12-12; no code yet.                                                              | M37; M51 for the exit   |

#### Tier 9 — Better-than-Bethesda capability stretch (post-Tier-4 horizon)

Plays to the ECS-native architecture and clean-room rebuild. Each
entry is something Bethesda demonstrably cannot ship on top of the
Papyrus stack-VM + non-deterministic save system. **No active work**
until M40 (streaming) and M45 (save/load) prove the underlying
state model holds up.

| #     | Milestone                     | Scope                                                                                                                                                                                                                                                                                                                                                                                                                                                                | Depends on                              |
|-------|-------------------------------|--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|-----------------------------------------|
| M50   | In-engine world editor        | ECS-native Creation Kit replacement: edit cells, place REFRs, paint terrain, edit lighting, with hot-reload to a running engine via the `byro-dbg` protocol. Linux-native, no Wine; undo/redo is free off the ECS snapshot machinery; saves diff against the parsed ESM into a content-addressed plugin. The largest single user-visible win the project can ship — and the existing debug-protocol crate already does ~60% of the wire shape this needs.        | M45, debug protocol expansion           |
| M60   | P2P co-op (≤ 4 players)       | Deterministic ECS state replication, host authority with host migration. Was always a community-mod hack on every Bethesda title — practical here because we don't have Papyrus stack-VM semantics fighting determinism. Engine ships P2P only; **no central server, no matchmaking, no telemetry.** R5's quest prototype must include a determinism analysis before this can ship.                                                                              | M45, R5                                 |
| M62   | LLM dialogue plugin (opt-in)  | Optional plugin wiring DIAL / INFO + custom Papyrus events to a local LLM (Llama 3.x via candle / mistral.rs). Off by default, opt-in per quest or per NPC; lives entirely in plugin space. Demonstrates what "ECS event hooks" enables that stack-VM Papyrus cannot. No network calls; LLM weights ship with the mod.                                                                                                                                            | M47.0, M43                              |
| M63   | OpenXR / VR                   | Full VR via openxrs. RT-first renderer is genuinely useful here — VR is the genre most starved of well-running RT content, and our forward-pass cost is already low. Stereo rendering through the existing pipeline; controller input through the existing input layer; M50 expanded for VR-aware authoring.                                                                                                                                                     | M27, M50                                |
| M64   | Procedural exterior cells     | Generate exterior cells from heightmap + biome rules + noise. Effectively unlimited worldspace; complements rather than replaces vanilla Bethesda exteriors. Starfield's procedural-planet model is the obvious comparison; ours can do better because cells are first-class ECS state, not save-file blobs.                                                                                                                                                       | M40, M50                                |

#### Tier 10 — Ecosystem unlock (post-Tier-4 horizon)

Realizes the architectural promise of content-addressed Form IDs and
clean-room data-only legacy compat. **No active work** until the
engine ships something playable for the existing community to mod.

| #     | Milestone                     | Scope                                                                                                                                                                                                                                                                                                                                                                                                                                                                | Depends on              |
|-------|-------------------------------|--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|-------------------------|
| M70   | Cross-platform builds         | Windows native (vanilla Vulkan, no portability layer) and macOS via MoltenVK. The project is Linux-first by primary maintainer setup, **not Linux-only by design.** CI matrix expands to all three platforms; Steam Deck falls out of the Linux build for free.                                                                                                                                                                                                   | —                       |
| M72   | Decentralized mod hosting     | IPFS-style content-addressed mod distribution: mod-id = content hash, dependency graph auto-resolves through the existing `plugin/resolver.rs` DAG. Realizes the full payoff of "no LOOT, no slot limits" — mods are addressable globally, no central marketplace, no Bethesda.net-style platform tax.                                                                                                                                                            | M46, M50                |
| M80   | glTF / USD export             | Round-trip Bethesda assets to industry-standard formats. Open NIF / NifSkope replacement: load any vanilla mesh, export to glTF + materials, edit in Blender / Houdini, re-import as a content-addressed plugin. Massive creative-pipeline unlock for modders who don't want to fight 3ds Max 2010 and a 15-year-old NIF plugin.                                                                                                                                  | NIF parser stable       |
| M81   | Visual scripting (BT-style)   | Behavior-tree node graph layered on M47.0 event hooks, for modders who don't write code. Same surface as Papyrus would expose, but with no language to learn. Complements rather than replaces M47.0 / M47.2.                                                                                                                                                                                                                                                       | M47.0, M50              |
| M82   | Asset preprocessing pipeline  | One-shot bake: BSA / BA2 → ByroRedux native asset format with optimal layouts (texture-streaming-aware mip ordering, cluster-aware mesh layout for M53). Ships once at install / mod-publish; runtime loads are 10× faster. Replaces the current "open the BSA, decode on demand" hot path with a memory-mappable bundle.                                                                                                                                          | M39, M53                |

#### Tier 11 — Performance ceiling (post-Tier-4 horizon)

Pure ceiling raisers: no new visuals or gameplay surface. They start only
when a real-content bench names them as the bottleneck. The live
bench-of-record shows the FO4 scenes fence-bound from their post-`b9e961eeb`
spawn views (see R6a-regress-22), and
`build_render_data` still walks every entity per frame, scaling linearly with
cell complexity. M52 is the lever for that regime.

| #     | Milestone                          | Scope                                                                                                                                                                                                                                                                                                                                                                                                                                              | Depends on |
|-------|------------------------------------|----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|------------|
| M52   | GPU-driven rendering               | Mesh shaders + task shaders, GPU frustum + cluster cone culling, indirect-from-GPU draw command generation. Eliminates CPU draw-submission overhead at 7 000+ entities (FO4 MedTek bench's actual ceiling). Falls back to current path on hardware without `VK_EXT_mesh_shader`. Closes the loop on R7 / M27: parallel ECS dispatch on the CPU side + GPU-driven submission on the GPU side.                                                       | M27        |
| M53   | Virtual geometry (Nanite-class LOD) | Cluster mesh format with deterministic simplification chain, GPU cluster selection per pixel. Makes M35 (.btr terrain LOD) obsolete in the good direction: load full-resolution geometry, GPU picks the right level. Same data structure works for static and skinned meshes (with care around bone-influenced clusters).                                                                                                                       | M52        |

### Parking lot (nice-to-have, no active work)

| #       | Notes                                                                                                                                                                            |
|---------|----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| M37.6   | DLSS2. Proprietary, 4070 Ti target. Post-M37 TAA is already solid; DLSS is a later polish pass if it ever becomes relevant.                                                     |
| M25     | Vulkan Compute — partially realised (clustered lighting / SSAO / SVGF temporal are compute-backed). Remaining work folds into M29 (skinning) and M37 (spatial filter).          |
| Full cosave save/load | M45 v1 ships a simple snapshot. Byte-compatible cosave format (load original-engine save into Redux, or vice versa) is speculative and not a priority.                         |
| Morrowind (TES3)      | NIF v3.x / v4.x is fundamentally different from the v10+ era ByroRedux supports — separate parser, separate ESM dialect, no BSA. Gamebryo 2.3 source we reference predates Morrowind's release; OpenMW is the canonical clean-room re-implementation. **Out of scope** unless explicit demand surfaces — supporting it would double the parser surface for one extra game. |
| Wave-4 feature tracks | The 2026-10 dependency refresh's candidate tracks, completed 2026-10-10 (details in [dependency-update-followups-plan.md](docs/engine/dependency-update-followups-plan.md) §Wave 4). **Surface-aware footsteps and impacts — implemented in full** (`886edcded`, `441d90c2f`, `1291f370a`): the Havok surface material flows from the bhk tree through `RigidBodyData::surface_material` + leaf-aligned `part_surface_materials` into each collider's user-data; footsteps select per-material (`select_footstep_sound`), and clutter impacts play from rapier's `ContactForceEvent::started` crossings (`impact_audio_system`, engine's first contact events) — both maps wait on IPDS/IPCT decode, so production stays a no-op until content data exists. **Zero-copy Scaleform — stood down**: #4717's pacing cut pass counts 4–6×, so the 5–8 ms per pass no longer clears the "still hurts" gate. **Cloth — blocked** on decoding `BSClothExtraData`'s packed Havok blob (the PHYSAL FO4+ problem), a research milestone of its own. **Collider debug view — assessed**: the real prerequisite is a line-list render pipeline (estimate M, verifiable on lavapipe); the color-by-material overlay is a consumer of the user-data this Wave put in place — schedule when a live physics-debugging need arrives. |

### What we are NOT doing (anti-scope)

Documented to keep "wouldn't it be cool if" suggestions from silently growing the cone:

- **Per-pixel parity with Bethesda's interior look.** Sessions 25–28
  showed the trap: chasing "chrome cushion" / "yellow fog" took 3
  sessions to find a missing texture and a Frostbite-curve adoption.
  ByroRedux is RT-first; matching a 2008–2015 forward-renderer's
  specific look is *not* the goal. Render correctly, ship.
- **Original-engine save-format compatibility.** M45 ships a
  structured ECS snapshot. Loading vanilla saves is a 6-month
  reverse-engineering project for an audience of approximately zero.
- **Mod-load-order tooling (LOOT-equivalent).** Content-addressed
  Form IDs are explicitly the architectural alternative. We do not
  ship a sorter.
- **Console releases / non-Linux primary support.** Linux-first. Windows + macOS are downstream if they happen.
- **Fallout 76 as a target.** It depends on online servers. Its parser
  sweeps stay, and its data files may be studied for Starfield.
- **Hosted online services.** No telemetry, no updater, no crash
  reporter posting upstream, no central server, no skin /
  monetization surface, no Bethesda.net-style mod marketplace.
  P2P co-op (M60, Tier 9) is **in scope** — engine ships the
  replication layer, never a server. Decentralized mod hosting
  (M72, Tier 10) is in scope — content-addressed, no central
  registry.
- **Cloning Papyrus VM semantics.** R5 (closed 2026-05-16) chose
  ECS-native: compiled `.pex` is decompiled and lowered onto ECS
  effects, and M47.3's SCDA interpreter lowers onto the same quest
  state. We are not implementing OpcodeFetch / OpcodeDispatch /
  StackFrame / StackUnwind in their original shapes. Better, not
  same.

---

## Architecture Decisions

### The keep list — what *not* to change despite temptation

These were re-examined in the 2026-04-22 architectural review and
deliberately kept. Document them here so they survive hype-driven
rewrite pressure.

| Decision                                     | Choice                                                         | Why kept                                                                                                                                                                                                              |
|----------------------------------------------|----------------------------------------------------------------|-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| ECS storage model                            | Per-component `Component::Storage` (SparseSet or Packed)       | No archetype store. Cheap to maintain, easy to reason about, fine at Bethesda entity counts (~1 200 dense interior, a few thousand streamed exterior). Archetypes would be seductive and wrong at these query shapes. |
| Lock model                                   | Per-storage `RwLock`, TypeId-sorted acquisition, lock_tracker   | Query methods take `&self`; multi-component queries acquire in `TypeId` order; `#313` cross-thread ABBA graph + debug tracker catches deadlock pre-parallel. Mature. Keep.                                          |
| NIF block dispatch                           | `Box<dyn NiObject>` over ~250 dispatch arms (live count in source) | Enum dispatch would cost more in maintenance than it gains in perf at these branch counts. Keep.                                                                                                                       |
| NIF versioning                               | Raw `bsver()` checks inline, not trait dispatch via `NifVariant` | Per `#437` / `#160` / `#323`: byte-level versioning is genuinely per-game-per-version. A trait would lie. The semantic `NifVariant` flags are used where useful; raw bsver is used where versioning is byte-level. Keep. |
| Plugin identity                              | Content-addressed Form IDs                                      | Eliminates load-order dependency + slot limits. Best single architectural call in the project. Keep.                                                                                                                  |
| Coordinate system                            | Z-up→Y-up with CW angle negation                                | Documented in `docs/engine/coordinate-system.md`. Keep.                                                                                                                                                                |
| Rendering                                    | RT-first, rasterized fallback                                   | Scoped to RTX 4070 Ti target. Correct for this hardware. Keep.                                                                                                                                                         |
| Legacy compat                                | Parse data, don't emulate engine                                | Better results, clean room, no copyright issues. Keep.                                                                                                                                                                 |
| Scripting                                    | ECS-native; bounded interpreter fallback under a per-frame statement budget | Eliminates Papyrus queue latency, stack serialization, orphaned stacks. R5's one-quest prototype (closed 2026-05-16) confirmed the call; M47.2 builds on it.                             |

### Risk-reducers (R1–R7, 2026-04-22)

Only **R2** (ESM typed sub-record decoder, Phase C) is still open; **R6a**, the
bench-of-record discipline, is a standing rule — a record more than 30 commits
old is stale. Full index: [`roadmap-history.md` §6](docs/archive/roadmap-history.md#6-risk-reducer-index-growth-tripwire-and-pacing-discipline).

### Growth discipline

The project's single biggest risk is **scope growth without compression**.
Tier ordering gives top-level backpressure; apply it inside crates too, and start feature-sized work from a reviewed PRD ([docs/prd/](docs/prd/README.md)). If a
single file crosses 3 500 lines, a struct crosses 50 fields, or a context
struct crosses 60 fields, treat it as a signal to investigate before adding,
not a stat to report.

**Tripwire today** (re-measured 2026-10-22 with `git ls-files '*.rs' | xargs wc -l`;
counts include inline test modules, not dedicated test files). Over the line:
`crates/physics/src/world/mod.rs` 5 617, `byroredux/src/inventory.rs` 4 442,
`crates/renderer/src/vulkan/volumetrics.rs` 4 281,
`crates/physics/src/water.rs` 4 208.
`translate/effects.rs`, `fragment/vm.rs` and `condition.rs` are now hub directories (#5800–#5804),
as are `misc/world/` (#6947) and `byroredux/src/material_translate/` (a19fc580c).
Before splitting one, grep for `include_str!` source-shape tests that read it.

### Pacing discipline

Audit cadence is delta-scoped and low-severity findings are bundled per theme
(full wording in [`roadmap-history.md` §6](docs/archive/roadmap-history.md#6-risk-reducer-index-growth-tripwire-and-pacing-discipline)).

- **Stale-bench discipline**: any change that touches a numbered claim here
  must refresh the claim, remove it, or move it to
  [`roadmap-history.md`](docs/archive/roadmap-history.md). No silent drift.

---

## Completed Milestones

One-liners grouped by area. Full rows for milestones closed before 2026-09-29
are in [`roadmap-history.md` §5](docs/archive/roadmap-history.md#5-tier-17-milestone-tables-with-full-rows);
per-milestone scope is in `git log`; session context is [HISTORY.md](HISTORY.md).

**Foundations** — graphics foundation, ECS / plugins / coordinates, the N23
NIF parser overhaul, the asset pipeline and the M24 Phase 1 ESM records:
one-liners archived 2026-11-02 in
[`roadmap-history.md` §5](docs/archive/roadmap-history.md#5-tier-17-milestone-tables-with-full-rows).

**Animation and actors**
M21 animation playback (.kf, linear/Hermite/TBC, 8 controller types, blending stack) ·
BSAnimNote / BSAnimNotes with IK hints · skeletal skinning end-to-end (#178) · M29 skinning chain verification · M29.5 GPU bone-palette
compute (Session 40) · M41.0 FaceGen heads (2026-05-05) · M41 NPC spawning — T-pose humanoids at REFR positions (2026-05-07), outfits via
OTFT + LVLI equip (2026-05-11) · Skyrim [Hand Equipment](docs/prd/hand-equipment.md) shipped (2026-11-29, #7397), including saved hand
state, NPC dual-wield loadouts, Papyrus readers, block and oil-pool checks. Held torches follow the animated left hand and burn for their
authored duration. [Bone-palette packing](docs/prd/bone-palette-packing.md) shipped (2026-12-01, #7672): the per-frame `bone_world` copy
moves each skinned slot's bound bones only, 89.5–95.5 % less on the five baselined cells
([figures](docs/engine/bone-palette-distribution.md#live-padding-on-the-baselined-cells)).

**RT renderer**
M22 RT-first multi-light (SSBO lights, ray-query shadows, RT
reflections, bounded material-aware path-traced GI, SVGF temporal,
composite + ACES) ·
M31 RT performance at scale (batched BLAS, TLAS culling,
importance-sorted shadow budget, distance-based ray fallback, BLAS
LRU eviction, deferred SSBO rebuild) ·
M31.5 streaming RIS direct lighting ·
M32 landscape terrain (LAND + LTEX/TXST splatting) ·
M33 sky & atmosphere · M33.1 cloud layers 2/3 + weather fade transitions ·
M34 exterior lighting (sun arc, TOD ambient/fog/directional, interior fill
split) · M32.5 per-game cell loader parity (Skyrim SE, FO4) ·
PERF-1 wall-clock bench and CPU hot-path profile (GPU-bound finding) ·
M36 BLAS compaction · M37.5 TAA (Halton jitter, motion-vector reprojection,
YCoCg clamp, mesh-id disocclusion) ·
R1 MaterialTable refactor (`GpuInstance` 400 → 112 B, 2026-05-01) ·
M-NORMALS per-vertex tangents and LIGHT-N2 display-space fog (2026-05-02) ·
M38 water (2026-05-11) · EFFECT-LIT effect-shader intensity (2026-06-03) ·
M37 SVGF spatial filter and M37.3 ReSTIR-DI (2026-06-18) ·
R6 scratch-buffer telemetry (`ctx.scratch`).

**World and streaming**
M40 world streaming (async pre-parse, LRU BLAS eviction, interior↔exterior
swap; 2026-05-24) · M35 terrain and distant LOD on every target (closed 2026-11-10, #6633).

**Scripting, physics, UI, audio, persistence**
M12 ECS-native scripting foundation (events + timers) · M28 Phase 1 physics (Rapier3D bridge) · M28.5 character controller (2026-05-22) ·
M30 Phase 1 Papyrus parser (logos lexer + Pratt expression parser, full AST) · M30.2 Papyrus Phases 2–4 (2026-05-23) · R5 Papyrus quest
prototype — verdict "go ECS-native" (2026-05-16) · M47.0 event hooks runtime and M47.1 condition evaluator (2026-05-23) · M47.2 full
scripting runtime (2026-10-12) · M20 Scaleform/SWF UI via Ruffle · R4 SWF/GFx decision — pinned Ruffle with ByroRedux-owned host profiles
(2026-07-25) · M44 spatial audio (2026-05-06) · M45 save/load and M45.1 live load-apply (2026-06-21).

**Playable vertical slice**
P0 input and interaction (2026-08-10) · P1 traversal · P2 melee → loot
loop · P3 HUD, inventory and player body · P4 authored objective with
dialogue (MS01, 2026-09-30) · P5 F5/F9 persistence and 30-minute soak
(2026-10-01).

**Quests & dialogue**
M43 closed 2026-10-30: quest core, Story Manager (`KILL` `CLOC` `AHEL` `SCPT` `ADIA` `LEVL` `ASSU` `AIPL` `SKIL` `JAIL` `CHRR` `REMP` `CAST` `CRFT`, FO4 `LCLD`; multi-quest nodes), NPC-to-NPC conversations, dialogue layers and voice (FO3/FNV, Oblivion, Skyrim `.fuz`), item drop and crafting built for it. Remainder named in its row.

**Debug & diagnostics**
M15 debug logging & diagnostics · debug CLI (`byro-dbg`) with
TCP protocol and Papyrus-expression query language ·
live ECS inspection (`find`, `entities(Component)`, screenshot).

---

## Known Issues

Open items only. Each closed item is removed at the session close that closes
it; the full list as it stood on 2026-09-29 (open and closed) is in
[`roadmap-history.md` §7](docs/archive/roadmap-history.md#7-known-issues-full-open-and-closed).

### Performance and measurement

- [ ] **R6a-regress-24 — HEAD is slower than `d9a201c71` on four of five scenes under a same-machine control**
  (2026-12-01, `6805b264b`; table under §Bench-of-record). Frame ms, control → HEAD, TAA / FSR Quality: Cornell 11.73 → 11.38 (−3.0%) / 8.36 → 9.10 (+8.9%); Prospector 12.22 → 12.69 (+3.8%) / 9.91 → 11.20 (+13.0%); Whiterun 12.43 → 14.80 (+19.1%) / 7.79 → 8.51 (+9.2%); MedTek 29.41 → 30.83 (+4.8%) / 16.78 → 18.71 (+11.5%); Dugout 15.98 → 17.89 (+12.0%) / 10.60 → 13.46 (+27.0%). FSR Quality ran at the same ray tier on both builds everywhere, with draw streams within 1%, so its deltas are not tier or draw count; Dugout's is the largest (+0.9 ms of its +2.9 ms in `gpu_main`, the rest outside it) and Prospector's the least explained (same tier 2, same 814 draws, +1.29 ms). The TAA deltas on Prospector and Whiterun are partly ray tier (tier 0 on HEAD, 0 / 1 / 1 and 1 / 1 / 1 on the control). Entity counts also moved (Prospector +81%, Whiterun +14%, MedTek −13%) with no change in draws. **Not yet attributed:** no bisect or per-pass breakdown was done in this refresh. Next: re-run Prospector, Whiterun and Dugout with `--rt-test-ray-quality-tier` pinned on both builds, then bisect the 2 350-commit window on Dugout FSR Quality. **R6a-stale-25:** at `ed2970307` the record is 722 commits old, and those commits changed memory, tree, skinning, fixed-tick, material, lighting, texture-streaming and worker-pool code, so re-run it before quoting any figure as current. Supersedes R6a-regress-23 (1–9% slower than `a3a7a43b0`, 2026-10-22; text in [`roadmap-history.md` §2](docs/archive/roadmap-history.md#2-superseded-bench-records)).
- [ ] **Papyrus interpreter: what the frame budget does not bound** (#5764).
  #5763 gave the four exclusive `Update` systems a shared 10 000-statement
  frame allowance (runaway frame 13.6 → 1.4 ms; a never-ending handler dies at
  100 000 statements over ~10 frames). Left: a burst pays ~0.8 µs a delivery
  to be deferred (5 000 references: 6.9 ms in the first frame); a value-called
  function or a frame holding an array/struct local cannot suspend;
  `reference_script_event_system` still walks the attached scripts (2.8 ns
  each). Numbers: `docs/audits/BENCH_vm-cost_after-5763.txt`.
- [ ] **R6a-regress-22 — residual after the camera move** (filed 2026-09-28,
  re-stated 2026-09-30 by #5128). The original reading ("FO4 frame time
  doubled between `4c9a5b36` and `99933f87b`, content unchanged") was a
  bench-camera move: `b9e961eeb` put the spawn, and with it the stepped
  camera's origin, inside the room. Pinned-pose control on Dugout TAA
  (orbit, 300 frames, 3 runs, isolated settings;
  `docs/audits/BENCH_R6a-regress-22_pose_control_4c9a5b36_vs_99933f87b.tsv`):

  | Camera origin | `4c9a5b36` | `99933f87b` |
  |---|---:|---:|
  | Each build's own spawn (the R6a comparison) | 10.20 ms (fence 2.65) | 25.56 ms (fence 19.82) |
  | Old spawn, pinned (identical final pose on both) | 10.24 ms (fence 2.71), 330 b | 10.92 ms (fence 5.33), 168 b |
  | New spawn, pinned | 27.14 ms (fence 18.96), 1396 b | 25.57 ms (fence 19.83), 659 b |

  So the old build is as slow as the new one from the new view, and batching
  merges MORE at `99933f87b`, not less. What survives is a small, view-
  dependent delta: +0.7 ms / fence +2.6 ms from the old pose (the clean read,
  same path end to end), −1.6 ms from the new origin (the orbit ends ~190 BU
  apart there on the two builds, so that read is not strictly like for like).
  Candidates for the old-pose fence growth: `186234944` (early-fragment-test
  opaque pipeline + 29.49 MB per-frame reservoir clear), `5eb07a4f3`,
  `0572bfd5a`. MedTek TAA (34.22 → 50.38 ms) was not re-measured; presumed
  the same mechanism until pinned. Any HEAD-vs-record comparison still needs
  `--no-auto-exposure` (the record ran without it).
- [ ] **FO4 Dugout Inn TAA regressed ~10% inside `e6282349..4c9a5b36`**
  (filed 2026-09-09): 10.09 → 11.12 ms at identical fingerprint and entity
  count, while Cornell and Dugout FSR Quality improved in the same runs.
  Raw rows are in `docs/audits/BENCH_control_e6282349_vs_4c9a5b36.tsv`, so a
  bisect needs no new baseline.
- [ ] **R6a-groundcover-1 — ground cover has never been costed.** The default
  bench scenes are four interiors plus Cornell, so the ground-cover path never
  runs. The fix: run `FSR_BENCH_SCENES="gridcross" scripts/fsr-bench-matrix.sh 3 300`
  once, set `scene_entity_floor` from the observed count, and add `gridcross`
  to the default set. Until then, accept no ground-cover perf claim in either
  direction.
- [ ] **`gpu_main` can read longer than the wall frame** (13.27 ms inside an
  11.12 ms frame), so per-pass attribution and negative "render recovery"
  cells are untrustworthy; wall and fence are unaffected. #4808 moved the
  bracket start to COMPUTE, cure unmeasured.

**Decided, do not re-file:** PERF-REGRESSION-6c56e311 (#2161). The ~2.2×
main-pass cost of glass-transmitting shadows plus the second diffuse GI bounce
was accepted on 2026-07-27 as a quality decision. Do not re-file it as a
performance finding. The measured knob table is in
[`roadmap-history.md` §7](docs/archive/roadmap-history.md#7-known-issues-full-open-and-closed).

### Correctness and content

- **Cell-placed skinned meshes** shipped (2026-12-07, #7536, [PRD](docs/prd/cell-skinned-statics.md)). Phase 1 (#7741) binds the in-scope placements; Phase 2 (#7742) verified their motion: no unresolved bone channel on any bound model, and the reference placements move ([census §2.2](docs/engine/cell-skinned-census.md#22-phase-2-channel-and-motion-results-7742)). In-scope placements, models / placements: Oblivion 7 / 243, FO3 24 / 334, FNV 11 / 56, Skyrim SE 132 / 4 807, FO4 224 / 16 847, Starfield 0 ([census](docs/engine/cell-skinned-census.md)). Bound models: Oblivion 6 / 7 (one node-tree-declined), FO3 24 / 24, FNV 11 / 11, Skyrim SE 132 / 132, FO4 223 / 224 (one unresolved-bone). Skin slots added on each reference cell, same order of games: 95, 9, 2, 5, 57. The untextured helper boxes that hid most of the FNV flag are no longer drawn (#7743).
- [ ] **Fire lighting: visual check done 2026-10-31, derived reach still unbounded.**
  `2325c1de`'s transported-field surface light (default since) was A/B'd on Skyrim
  hearths with `BYRO_FIRE_VOLUMES=0` against an ON-vs-ON control: no blow-out
  (figures in [`procedural-volumetric-fog.md`](docs/engine/procedural-volumetric-fog.md));
  the FNV half is owed on exterior fire (its interiors have no flame volume). The
  derived cull radius `sqrt(luma / 1e-3)` sits at its 64 m clamp for every hearth,
  so the `OVERSIZED REACH` canary fires for each: one extra light per cluster, not
  a visual defect. Owed: a reach that tracks illuminance relative to the cell's
  ambient, then retire or retune the canary. Captures: `~/Downloads/fire-lighting-ab/`.
- [ ] **CHARAL runtime-dead surface.** The 2026-08-15 audit verified 62
  constants with zero mismatch at that HEAD; #5238 later falsified the
  then-current NPC Health row (fixed, and the capture's Health rows are now
  split player/NPC — #5342), so treat that "zero mismatch" as dated, not
  standing. FO3, FNV, Skyrim, FO4 and Oblivion reach actors (Oblivion since #7010). Still open:
  - `regen` is live for FO3/FNV Action Points (#6350) and Oblivion Fatigue / Magicka at the load order's rates (#7197); Skyrim has no Stamina row.
  - `affliction_tick_system` is never registered.
  - FO76's capture is locked with no builder; Starfield waits on pending data.
- [x] **MQ101 residue.** The quest plays end-to-end (live-verified
  2026-09-13), when the race menu auto-accepted. `ShowRaceMenu` now opens the
  native race and sex page ([ui.md](docs/engine/ui.md#race-menu-gui-page-002--003));
  `Fragment_11`'s `AddRaceSpells()` lowers onto the player's RACE `SPLO` set (#4415,
  `9813af435`). M48 Phase 5 is closed (#6667): `m48-race-menu.sh` passes on
  Skyrim SE and FNV. The menu stays open until accepted, the quest keeps
  running (FNV `VCG01` reaches stage 40 while the menu is up).
- [ ] **Not yet checked on screen** (*tracked here only*): the tree stand-in's whole-plant billboard (`50abc1c22`) and per-blade grass root angles (`0392c0d1e`).
- [ ] **Scripted `Disable()` takes effect on the next cell load.** Live disable
  needs per-placement GPU and physics teardown. Scripted `Enable()` builds disabled
  objects and actors in the live cell (`cell_loader::enabled`, #7465).
- [ ] **`NiStencilProperty` is parsed but never applied** (stencil test off,
  stencil-less `D32_SFLOAT`). Needs per-material stencil variants plus a
  stencil format, so it waits for a consumer (*tracked here only*).
- [ ] **One Starfield NIF (`meshes\marker_radius.nif`) asks for a 318 MB
  single allocation**, above `MAX_SINGLE_ALLOC_BYTES` (256 MB); raising the
  cap weakens the hostile-`u32` defence. One file in the corpus.
- **Starfield material maps** shipped (2026-12-07, [#7419](https://github.com/matiaszanolli/ByroRedux/issues/7419),
  [PRD](docs/prd/starfield-material-maps.md)). Reach over database records: opacity 1,953/2,875 (held: 920 no flag, 2 by layer), roughness 9,447/9,447, metalness 4,291/4,291, occlusion 3,276/3,276. Roughness/metalness GPU main-render delta on one table: none resolved (medians within 0.10 ms, samples 0.6 to 9.1).
  Added texture, all levels / floors, at most ([record](docs/audits/SF_MATERIAL_CENSUS_2026-11-26.md)): opacity 1.19 GiB / 58 MiB, roughness 5.32 / 159, metalness 2.44 / 74,
  occlusion 4.56 / 119, all four 13.48 / 408; by path: layer unresolved 2, no flag 926. Resident: sagebrush opacity +2.7 MiB, Gagarin statue roughness and metalness +1.3 MiB, ribcage occlusion +0.7 MiB.
- [ ] **Starfield material leftovers from #3398** (*tracked here only*, except
  #5509): a live Cydonia render (waits on the load fitting in memory,
  [PRD](docs/prd/memory-residency.md), active); decal settings, UV transform,
  address mode, shader route, flow, layer opacity mixing and collision material
  unread; two-sided source not established; emissive brightness parked;
  glass-coverage signal undecided; remaining blend modes (#5509).

- [ ] **Parsed-but-unconsumed minimal records** (TD6-2026-10-25-01, #6387).
  Twenty `EsmIndex` maps built from EDID+FULL-only record types have no reader
  outside tests/examples (`dispatch_misc_stub.rs` is the deliberate parking
  lot), and each costs a `HashMap<u32, MinimalEsmRecord>` plus String allocs on
  every FNV/FO3/Oblivion load. The ones that are owed a consumer:
  - `birthsigns` (BSGN) — Oblivion birthsign abilities never reach the player
    ruleset.
  - `hunger_stages` / `dehydration_stages` / `sleep_deprivation_stages`
    (HUNG/DEHY/SLPD) — FNV Hardcore needs; `charal-fnv` has no consumer.
  - `recipe_records` / `recipe_categories` (RCPE/RCCT) — crafting.
  - `camera_shots` / `camera_paths` (CAMS/CPTH) — the load-screen MOD2 camera
    paths (not modelled; the cover uses a fixed stage camera, #6194).
  - `default_objects` (DOBJ) — engine default forms.

  No owner yet, so candidates to drop (the group then falls to
  `skipped_unconsumed_groups`, which already reports it): `animation_objects`
  (ANIO), `menu_icons` (MICN), `ammo_effects` (AMEF), `load_screen_types`
  (LSCT), `placeable_waters` (PWAT), `sigil_stones` (SGST), `debris` (DEBR),
  `ragdolls` (RGDL), `casinos` (CSNO), and Oblivion's `clothing` (CLOT) /
  `apparatuses` (APPA), whose records are read through `items` and `cells.statics`
  instead. Re-derive the list
  with `grep -w <field>` outside `tests/`, `examples/`, `index.rs`, `parse.rs`
  and `dispatch_misc_stub.rs`.

### Infrastructure and tooling

- [ ] **CI's lock-order detector job fails** (2026-12-25): taking `SeatReservations` while holding `Furniture` closes a cycle; 9 sandbox and travel tests panic. Reproduce with `BYRO_LOCK_ORDER_CHECK=1`.
- [ ] **Offline texture-set upscale finalization.** `tools/texture-upscale`
  works end-to-end: set discovery, TOML manifests, an external ESRGAN-family
  pass, companion-map upsampling and provenance. Remaining: per-game/per-role
  DDS compression and mip generation, BC5/BC7 decode, and material-slot-aware
  discovery.

---

## Project Stats

Workspace counts at the Session 128 close (2026-12-25, `938e10c0b`). The NIF sweeps retain their measurement dates below.

| Metric                                  | Value                        |
|-----------------------------------------|------------------------------|
| Rust source lines (tracked `.rs` in `src/` dirs, excl. `third_party/`) | 1 121 708 |
| Rust total lines (tracked `.rs`, excl. `third_party/`) | 1 195 803 |
| Source files (tracked `.rs`, excl. `third_party/`) | 2181 total · 2038 outside `tests/` dirs |
| Workspace members                       | 40 (count the `[workspace] members` block only; 35 crates — `video`, `bink2`, `binkaudio` joined in Session 111, `native-ui` with M48 GUI-PAGE-006, `xwma` with the xWMA PRD — + `byroredux` binary + 4 tools — `tools/nifskope` is on disk but not a member) |
| Tests                                   | **14 738 passing, 0 failing, 608 ignored** (`cargo test --workspace --no-fail-fast` on rustc 1.100.0, 2026-12-25). Pass `--no-fail-fast` so the count includes suites scheduled after any failure. |
| Open issue directories                  | 7762 (`.claude/issues/`)     |
| NIFs in per-game integration sweeps     | **562 069** across eight games (Skyrim SE re-measured 2026-09-29 at 33 468 over 8 archives, #3712 added Animations; FO76's tail closed by #3461 and the 2026-10-03 re-measure (#4628) swept 102 980 over 5 of its 20 mesh-bearing archives; Skyrim LE 22 466 gated since fb8173fe0; earlier widenings #3369/#3466, Oblivion DLC #3925, Starfield #4440). Oblivion 9 612 · FO3 17 172 · FNV 20 746 · Skyrim SE 33 468 · Skyrim LE 22 466 · FO4 235 082 · FO76 102 980 · Starfield 120 543. |
| Per-game NIF clean-parse rate           | See the [compatibility matrix](#compatibility-matrix) — it is the single home for per-game parse rates, sweep dates and residual truncation tails. Summary only: 100% clean on all eight titles (Starfield re-measured 2026-09-24 #4440; FO76's `GeneratedMeshes` truncation tail closed by #3461 and re-measured 2026-10-03, #4628). |
| Supported archive formats               | BSA v103/v104/v105, BA2 v1/v2/v3/v7/v8 |

### Repro commands for every bench claim

> **CWD matters** — see the repro-command CWD note under §How to run a bench
> (and the `--game` CWD-immune alternative there). **Retired rows** (the
> single-scene R6a-stale-15 set, the sweetrow single-mesh figure) are in
> [`roadmap-history.md` §8](docs/archive/roadmap-history.md#8-retired-repro-table-rows).

| Claim                                                                     | Command                                                                                                                                                                                        |
|---------------------------------------------------------------------------|------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| **Worker pool** — the figures under §Worker pool | sites: `rg -n 'ThreadPoolBuilder\|thread::Builder' byroredux/src`, comments and `worker_pool/` excluded; wait and worst frame: from FNV `Data/` with `BYRO_HOUR=14`, `--grid -17,0 --radius 1 --wrld WastelandNV --upscaler taa --rt-test-ray-quality-tier 0 --camera-pos -67920,8480,-2800 --camera-forward 0,-0.12,-1 --bench-mode renderer-static` (the `bench:` line carries `wait_max_ms=`); per kind: the same pose with `render.texture_streaming` on and `<BYRO_CACHE_DIR>/terrain-height` removed, held with `--bench-hold`, then `workers.status`; threads: `scripts/worker-pool-sample.sh` |
| **Crafting station query** — the latency, evaluation and catalog figures in the #7654 row | release build held with `--bench-hold` (`BYRO_DEBUG_SERVER=1`) at the Skyrim forge `001048BA` in `WarehouseCrafting` and the New Vegas reloading bench `00171B9A`, then `craft bench 2000` through `byro-dbg`, three runs each. Catalog build time and memory came from a temporary release test that is not checked in ([corpus §11](docs/engine/crafting-corpus.md#11-acceptance-routes-and-the-measurement-baseline)) |
| **Memory residency** — the RSS and VRAM figures under §Memory residency, and its soak | `BYROREDUX_MEM_RUNS=3 docs/smoke-tests/mem-residency.sh`; soak: `BYROREDUX_SOAK_TEXTURE_STREAMING=0 env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run -a docs/smoke-tests/p5-soak.sh fnv` |
| **Texture streaming (M39)** — every figure under §Texture streaming except the A10 reading | `BYRO_DEBUG_SERVER=1 BYROREDUX_SETTINGS_PATH=<toml> target/release/byroredux --game <g> --cell <cell> --bench-frames 300 --bench-hold`, then `tex.residency` and `tex.missing` through `byro-dbg`; the `tex-stream:` line prints floor-ready and settle. The TOML holds `version = 1`, `[settings]`, `"render.texture_streaming" = "on"` (`"off"` for the control) and, for A8, `"render.texture_budget_mib" = <MiB>.0` |
| **Bench-of-record (LIVE)** — the command behind every FPS/ms figure in the live bench table above (§Bench-of-record, HEAD `6805b264b`, 2026-12-01). Per-scene CWD applies; scene subset via `FSR_BENCH_SCENES`, output via `FSR_BENCH_OUT`. The default set is four interiors plus Cornell — no ground cover (R6a-groundcover-1). | `scripts/fsr-bench-matrix.sh 3 300` |
| **Papyrus interpreter cost census** — every µs/ms figure in the interpreter Known Issue (idle scan, `OnCellLoad` burst, polling, runaway cap) | `cargo test -p byroredux-scripting --release --lib -- --ignored --nocapture vm_cost` |
| **Scripted-scene A/B** — the +0.16 ms / +1.0% figure: BleakFallsBarrow01 from Skyrim `Data/`, 3 alternating runs with and without `--scripts-bsa` (the ~70 µs per-system figures come from the log patch recorded in the audit file) | `byroredux --esm Skyrim.esm --cell BleakFallsBarrow01 --bsa "Skyrim - Meshes0.bsa" --bsa "Skyrim - Meshes1.bsa" --textures-bsa "Skyrim - Textures0.bsa" … --upscaler taa --bench-frames 600 --bench-mode renderer-stepped --bench-camera orbit [--scripts-bsa "Skyrim - Misc.bsa"]` |
| **Same-machine control** (the method that makes a refresh interpretable — see **Standing methodology** under How to run a bench; used to prove PERF-REGRESSION-6c56e311 was code, and to prove R6a-stale-17's apparent regressions were not). Rebuild the prior record's commit in a worktree and bench it in the same session under the same load; the harness must be byte-identical at both commits (`diff` both scripts before trusting the comparison). | `git worktree add <dir> <prior-commit> && cd <dir> && cargo build --release && FSR_BENCH_SCENES="cornell prospector medtek" FSR_BENCH_OUT=<dir>/out <dir>/scripts/fsr-bench-matrix.sh 3 300` |
| **Upscaler SSIM quality matrix** — the SSIM / outlier-percentage figures quoted for every preset (Cornell Quality 0.9554 SSIM / 1.68% outliers, Performance 0.9199 / 5.39%; FO4 Dugout higher SSIM, worse outliers). Scores each preset against the native TAA render over five deterministic `--bench-camera` paths. Append `game` to score real game content instead of the redistributable Cornell scene. | `cargo test --release -p byroredux --test upscaler_quality -- --ignored --nocapture` |
| Megaton interior parse-side 929 REFRs (2026-04-19; test lives in the plugin **lib**, so a `--test parse_real_esm` filter runs 0 tests — #5070) | `cargo test -p byroredux-plugin --release --lib -- --ignored --exact esm::cell::tests::integration::parse_real_fo3_megaton_cell_baseline`                                                      |
| Per-game full mesh sweep (clean rates above; recoverable 100% gate)       | `cargo test -p byroredux-nif --release --test parse_real_nifs -- --ignored parse_rate`                                                                                                          |
| FO3 ESM parse floors, #3756 (index sum ≥ 44 000, measured 44 718 — an index sum that double-counts by design, not a record count; the file holds 718 952 records; placed refs ≥ 573 000; exterior cells ≥ 41 900) | `cargo test -p byroredux-plugin --release --test parse_real_esm -- --ignored --exact parse_rate_fo3_esm`                                                                                       |
| FNV ESM parse floors (index sum ≥ 76 000, measured 82 430 on 2026-12-09; same index-sum caveat as the FO3 row; a real-data pin since #7832) | `cargo test -p byroredux-plugin --release --test parse_real_esm -- --ignored --exact parse_rate_fnv_esm`                                                                                       |
| Dialogue greeting + force-greet census floors, #5367 (FNV: GREETING/HELLO topics exist, ≥438 greeting DIALs [parser-measured 438], ≥330 Dialogue-procedure PACKs with ≥260 PKDD topics [332/263]) — the source of the dialogue counts in M43's row | `cargo test -p byroredux-plugin --release --test parse_real_esm -- --ignored dialogue_greeting` |
| **M-LIGHT Lighting fidelity** — settled tiers and pinned-tier ms (Phase 1b, `688f42705`); the L4 tier-3 deficit (A7, Phase 2 exit, `docs/audits/MLIGHT_phase2_exit_A7A8_a89ca367e.tsv`); A15/A16 reference gates | `scripts/m-light-baselines.sh` (per-scene CWD handled; `BYROREDUX_MITSUBA_PYTHON`); `scripts/m-light-gates.sh` (default `--gates A15,A16`; `--gates A7,A8` for the deficit) |
| Story Manager census floors, #5366 (Skyrim: 571 nodes / 24 event mnemonics / 448 SMQNs / 1191 SM-referenced quests / 441-of-443 sibling integrity, exact; FO4: 311 / 17 count floors) — the source of every SM count claim in M43's row and the live smoke's target chain | `cargo test -p byroredux-plugin --release --test parse_real_esm -- --ignored story_manager` |
| **SpeedTree decoding and generation** — every figure under §SpeedTree trees (the three base masters and archives in `crates/spt/src/recon/games.rs`) | `cargo run --release -p byroredux-spt --features recon --example spt_census -- --coverage` |

**Rule**: every "FPS / ms / count" claim in this document must have a
repro command in this table. `/session-close` refuses edits that add
a new claim without one.

---

## Reference Materials

| Resource                   | Location                                               | Purpose                                              |
|----------------------------|--------------------------------------------------------|------------------------------------------------------|
| nif.xml (niftools)         | `docs/legacy/nif.xml` (authoritative at `/mnt/data/src/reference/nifxml/nif.xml`) | NIF format spec (8 563 lines)                        |
| Gamebryo 2.3 source        | External drive                                         | Byte-exact serialization reference                   |
| FNV / FO3 / SkyrimSE data  | Steam library (env var overrides, see README.md)       | Primary test content                                 |
| Creation Kit wiki          | uesp.net                                               | Record type documentation                            |
| Coordinate system docs     | `docs/engine/coordinate-system.md`                     | Transform pipeline, CW convention, winding chain     |

---

## Crate Map

| Crate                         | Focus                                                                                                           |
|-------------------------------|-----------------------------------------------------------------------------------------------------------------|
| `byroredux-core`              | ECS, math, animation engine, string interning, Form IDs                                                         |
| `byroredux-renderer`          | Vulkan + RT (ash, gpu-allocator, acceleration manager, pipelines, SVGF, TAA, composite, caustic, SSAO)          |
| `byroredux-platform`          | winit, raw handles                                                                                              |
| `byroredux-plugin`            | Plugin manifests, DAG resolver, ESM/ESP/ESL parser, cell loader helpers                                         |
| `byroredux-nif`               | NIF binary parser (~250 dispatch arms — live count in `crates/nif/src/blocks/mod.rs`), import-to-ECS, animation import |
| `byroredux-bsa`               | BSA (v103/v104/v105) + BA2 (v1/v2/v3/v7/v8, GNRL + DX10) readers                                                 |
| `byroredux-bgsm`              | FO4 / Skyrim SE / FO76 external material files (BGSM / BGEM v1–v22)                                              |
| `byroredux-sfmaterial`        | Starfield `materialsbeta.cdb` component-database reader (`.mat` JSON descriptors resolve through it)            |
| `byroredux-spt`               | SpeedTree `.spt` binary parser (Oblivion 4.x / FO3+FNV 5.x), placeholder-billboard fallback                     |
| `byroredux-terrain-height`    | CPU terrain height maps from authored, normal, or diffuse textures, with BC4 DDS and mip generation              |
| `byroredux-facegen`           | FaceGen sidecar parsers — `.egm` geometry morphs, `.egt` texture morphs, `.tri` animated morph targets          |
| `byroredux-physics`           | Rapier3D bridge (M28 Phase 1, kinematic character controller M28.5)                                             |
| `byroredux-scripting`         | ECS-native events + timers + condition evaluator (M47.1) + `papyrus_demo` hand-translations                     |
| `byroredux-papyrus`           | Papyrus `.psc` parser (lexer + Pratt expression parser + statement/script parsers + full AST, M30.2)            |
| `byroredux-ui`                | Scaleform/SWF via Ruffle                                                                                         |
| `byroredux-debug-ui`          | Embedded egui debug overlay (egui-ash-renderer Vulkan pipeline, F-key toggle)                                   |
| `byroredux-native-ui`         | The player's HUD and native pages (pause, settings, inventory, barter, crafting, dialogue, chargen) on egui (GUI-PAGE-006) |
| `byroredux-debug-protocol`    | Wire types + component registry for debug CLI                                                                    |
| `byroredux-debug-server`      | TCP debug server (Late-stage exclusive system)                                                                   |
| `byroredux-cxx-bridge`        | C++ interop via cxx                                                                                              |
| `byroredux-audio`             | 3D spatial audio via kira 0.12 (spatial sub-tracks, reverb send, streaming music voices the music controller drives — M44) |
| `byroredux-xwma`              | RIFF xWMA parsing and in-process WMA v2 decoding through the pinned static FFmpeg decoder                         |
| `byroredux-boot-request`      | The launcher → engine handoff contract (`BootRequest`: what to play, not which flags express it)               |
| `byroredux-game-detect`       | Install detection and pre-launch validation                                                                    |
| `byroredux-settings-io`       | Persistent user settings — `(id, value)` pairs overlaid on the universal registry                              |
| `byroredux-save`              | M45 save/load — full-ECS-snapshot format, type-erased registry, atomic write + ring                            |
| `byroredux-hkx`               | Minimal safe Havok packfile reader (Skyrim LE/SE and FO4 skeletons, clips, and FO4 behavior graphs)             |
| `byroredux-fsr3-sys`          | Narrow Rust ABI for AMD FidelityFX FSR 3.1's Vulkan upscaler (no frame generation)                             |
| `byroredux-mod-runtime`       | Sandboxed executable-mod runtime — WebAssembly Components behind semantic host services                        |
| `byroredux-menuxml`           | Oblivion / FO3 / FNV legacy MenuXml UI — FOLD evaluator, layout, CPU raster (M48.4/M48.5)                      |
| `byroredux-pex`               | Compiled Papyrus `.pex` reader + decompiler (Skyrim / FO4 / FO76 / Starfield)                                  |
| `byroredux-video` · `-bink2` · `-binkaudio` | Movie playback: Bink 1 via `mercs2_bink`; clean-room Bink 2 video and Bink Audio decoders (read each `CLEANROOM.md`) |
| `byroredux-sdk`               | Public tooling APIs — Studio document state, typed edit commands, actor-value snapshots                        |
| `byroredux` (binary)          | Game loop, cell loader, fly camera, animation system, render data collection, NIFAL translation boundary         |
| `tools/byro-dbg`              | Standalone debug CLI (TCP client, REPL)                                                                          |
| `tools/byro-detect`           | Headless install discovery + validation (the launcher's detection path with no window, GPU or engine)          |
| `tools/byro-launcher`         | Launcher UI (eframe/glow) — finds installed games, checks them, starts the engine                              |
| `tools/texture-upscale`       | Offline BSA/BA2 texture-set discovery and reference-guided semantic-map upscaling                                |
