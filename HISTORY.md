# ByroRedux — History

Session narratives and audit-bundle closeouts, newest first. Append-only.
For current state see [ROADMAP.md](ROADMAP.md); for fine-grained archaeology
see `git log`.

New entries are drafted by `/session-close` at the end of each working
session. Since Session 77, each entry also carries a one-movie tag picked to
fit that session's theme — purely a mnemonic, not a fact to verify. The
canonical entry shape is:

```
## Session N — "<Movie Title>": <one-line theme>  (YYYY-MM-DD, <commit range>)

<one-paragraph "why this session happened">

- **Bucket A** — bullet list of concrete shipped work, with issue refs
- **Bucket B** — …

<one-line "net effect" — test count delta, LOC delta, any bench delta>
```

Anything that's not a session narrative (per-issue archaeology,
closed-issue lists, resolved-known-issue logs) should not land here.
Commits hold that record.

---

## Session 128 — "The Long Night": the radiance cache starts holding real radiance, Fallout 4 actors sit and sleep, and CI stays red from 2026-12-15  (2026-12-10 → 2026-12-25, `52b3bb4d8..938e10c0b`, 223 commits)

This entry covers about two weeks that had no close of their own. Most of the work was the radiance cache's first phase, the denoiser's measurements and design, interior shaft coverage and Fallout 4 actor behaviour. Main stopped compiling more than once and was repaired in the window (`f6a0e6a82`, `bc3b4afd9`, `8fbd8ce06`). CI has not passed since `bbec28bfb` (2026-12-15); at the close its lock-order job fails on a `Furniture` / `SeatReservations` cycle (9 tests), which a plain local run does not see.

- **Radiance cache** — the update and resolve passes compile and run (`c1c27b971`), keep a capped history (`35ad5fa2d`), launch in a random order so the surviving sample is no longer biased (`8f2fc9ac4`), use logarithmic levels (`10dbf012e`) and a debug view (`a06cc54c2`). Audit follow-ups: one voxel owns a slot per frame (#8100), the design shows the real hash (#8101), the update pass's stage flags are checked against its SPIR-V (#8102). It stays behind `--rt-test-lod-telemetry`.
- **Denoiser (M54)** — the PRD went ACTIVE (`17d3a71aa`), Phase 0 has a design draft, and the KP-16 fit check found a one-dispatch pass fits four of five scenes warm and cold, not Dugout Inn (`4d583234a`, `cf5f521c8`).
- **Sky, volumetrics and lighting** — the cloud type became a state of the deck (`ef4fb3429`). The A9 interior-shaft gate now judges the largest coherent blob (`55eec19aa`, Refs #6727); #6727 is still open. SVGF's a-trous pair is billed at its real size (#8099), a failed geometry build no longer leaves half a buffer pair published (#8103), and the unused `XATR` path is gone (#8098, #8104).
- **Actors and AI** — Fallout 4 actors sit and lie down on decoded clips (`374607963`, `869d93f9f`), night sleepers reach a bed (`e2b78f79e`, `cbef57d38`), and linked-reference packages and conditions work (`9c4394621`, `af56d021d`). Tilted corpses compose correctly (`3adcb1ac7`); Skyrim's held-only furniture rule is back (#8094).
- **Gameplay, plugins and memory** — Fallout 4 chemistry and cooking award experience (Refs #7761), a virtual legacy index serves OBSE / xNVSE lookups (`e7ae0d915`), and locations and quests merge under the default policy (Refs #6670). Memory residency closed Phases 6 and 7 (`61e7fa1dc`, #7723).
- **Audits** — the 2026-12-14 to 12-24 findings landed in part (#8041, #8042, #8044, #8046–#8051, #8091–#8095). #8106 records that alternate textures are still not applied on FO3, FNV and Skyrim.

Net: tests 14 533 → 14 738 passing, 0 failing, 608 ignored (+205); Rust source lines 1 107 791 → 1 121 708 (+13 917), 2181 tracked files (+35), 7762 issue directories (+93). No bench refresh: the record (`6805b264b`) is 946 commits old.

---

## Session 127 — "Total Recall": released cell records are read back from their plugin, saves and scripts stop losing state across a load, and the helper consolidation that broke the build is repaired  (2026-12-08 → 2026-12-10, `712712632..ed2970307`, 190 commits)

Several sessions shared one checkout again. Most of the window drained the 2026-12-07 audit suite and the performance and tech-debt audits of 2026-12-09, while memory residency ran from Phase 1 to the slices of Phase 6. A late consolidation commit left the default test run unable to compile; the close repaired it. CI's clippy job still fails, mostly on unfinished movement code, and CI has not passed since `aa8cc32bc` (2026-12-09).

- **Memory residency** — process VRAM is NVML's per-process figure (#7717) and the soak gates session growth (#7718). A placed reference is 56 bytes and terrain stays as its LAND record until read (#7719); placements share collision shapes and archetype idles build on first need (#7720); the host keeps only the unflushed geometry tail and dead texture roles are not resolved (#7721). Phase 6 (#7722, open) added a locator that decodes a released cell from its plugin (`338898256`), moved the whole-index walkers to it (`52289ea04`) and releases cell references on unload (`1db2190e7`, `9e2ee817f`). The jail table, which those walkers had made quadratic, is built in one pass again (`2ffbadc02`).
- **Saves and scripts** — a load re-seats item instances and reads FormIDs through the incoming load order (#7817, #7819, #7950). Script writes survive `Start()` and a disabled actor's build (#7820, #7824), globals and package progress are restored (#7856, #7857), and JsonUtil, JContainers, schematic and Papyrus float inputs are bounded (#7821–#7823, #7858, #7932).
- **Gameplay** — a race chosen in character creation moves skills and abilities (#7828), four Fallout perks run their stage scripts (#7831), and sleeping heals and is visible to scripts (#7833, #7834). Quest, non-playable, sigil-stone and ingredient items behave as authored (#7837, #7840–#7842); kills, load doors, leveled chance-none globals and Skyrim sounds were corrected (#7803, #7804, #7829, #7830).
- **Rendering, UI and audio** — a traced GI path that returns black no longer takes the whole sky (#7816), the radiance cache telemetry is per frame slot (#7871), and the legacy specular mask leaves glass and mirrors alone (#7839, #7848, `216e62224`). Dialogue movies and documents close or fall back (#7860, #7861, #7933) and a dying audio stream is reported (#7827). The reference-lighting captures compare each run with its own seed's anchor (`2a97afaf0`, #6595).
- **Performance and mods** — the 2026-12-09 performance audit's findings landed (#7959–#7968). Mod import and preflight handle a copied base master, a missing `--game` and unread menu replacements (#7838, #7881, #7882).
- **PRDs and movement** — Portable Save References was superseded by the legacy-mod save requirements (`efc05c64c`), and review rounds were folded in across the active PRDs. SpeedTree Phase 3 got its review ledger and a first held-out recognition score (#7449). Gait and transition systems were wired behind a `PrePhysics` stage, in the same commit that added file-mapped plugin reads (`8f082597c`).
- **Consolidation and its repair** — `69c15ae1f` merged the hash, random, scanner and DXGI helpers and changed behaviour doing it: the story-manager random generator stopped advancing, condition string IDs lost case folding, uncompressed BA2 textures got a block-compressed header, the save fingerprint moved and two SpeedTree examples stopped compiling. `bdc2795db` restored all of it and `c29b1ec6a` cleared the remaining failing guards, some older. Several of the issues it closed are only partly done; each carries a comment saying what remains (#7973, #7974, #7977–#7979, and #8006, which is not done). Smoke-script edits for #7895–#7900 landed with those issues left open (`490c53caf`). Seven audit skills were brought up to date (`2f2852271`).

Net: tests 14 367 → 14 533 passing, 0 failing, 589 ignored (+9); Rust source lines 1 097 329 → 1 107 791 (+10 462), 2146 tracked files (+14), 7669 issue directories (+75). No bench refresh: the record is 722 commits old (R6a-stale-25).


## Session 126 — "The Day After Tomorrow": texture streaming turns on for BA2 games, the cloud deck starts to move, and the 2026-12-07 audit suite drains through actors, ragdolls and the Papyrus decompiler  (2026-12-07 → 2026-12-08, `daa8897c0..2d7c13c83`, 140 commits)

Several sessions again shared one checkout. Texture streaming met its Phase 2 exit and became the default for BA2 sources, the Cloud Styles PRD went from approval to its first shapes in a day, and three PRDs shipped. Most of the remaining commits are fixes from the 2026-12-07 audit suite, whose 133 issues were snapshotted at the start of the window.

- **Texture streaming** (#6629) — the wanted mip is sized for the render extent and sampler bias (`dbccb92ae`); A11 passed on FO4 once every judged run had its own seed (`792fdd40c`, `706212ea2`); Starfield A6/A7 passed (`62503e631`), and BA2 DX10 sources stream by default under the new Auto / On / Off setting (`7e84795be`). Derived mask pairs and pending terrain height maps hold their room in the budget (`0d1f7f80c`, #7798). The PRD took review round 7 and the owner approved it (`01e336a25`). Phase 4 started with BSA floor extraction (`dd50745c1`).
- **Sky and weather** (#7938) — the Cloud Styles PRD was approved and went ACTIVE (`bf3d65ae3`, `0c211dfce`). Phase 0 recorded the baselines and the shape design (#7939), then the deck moves and changes shape (`a9c1b4093`), takes its own noise and cumulus shapes (`3592dd30c`), and lights cumulus with a third octave and Beer's-powder (`b4f7ba965`). The WTHR wind byte covers the whole circle (#7808), a region's weather table replaces the climate list (#6772), and a capture kit checks the fog curve against New Vegas (`a5c04cd21`).
- **Lighting and rendering** — the Nellis hangars' volumetric artifact was fixed by lighting through their modeled openings (`c119c39c8`, pinned by #7947). The radiance-cache design, its own descriptor set and the Phase 2 cache lookup landed (`fe132e7cd`, `65abea8bd`, `a6d9cd83f`), then their validation and clippy errors were fixed (`dbb7d35cf`). Starfield occlusion darkens untraced ambient light (#7423) and Starfield material maps shipped (`956bb79de`). Glass is inferred from a mesh name only when the mesh blends (#7810), grass takes its colour from its floor (`0800e7534`), and reference lighting reached revision 74 (`7848a8411`).
- **Physics and ragdolls** — ragdoll bodies get Havok's authored inertia (#7943), thin bodies get enough to survive contact (#7936), and hard landings stay under the angular caps (#7946). Cell unload reclaims the physics bodies of newcomers (#6632). FO4 corpses whose XRGD ends in a zero-offset tail are posed (`38e7304a9`), FO4 LAND colliders carry their ground's MATT material (`216260424`), and water wave headings left the world-position phase (#7807).
- **Actors and gameplay** — placed leveled-creature references spawn (#7811) with their level offset, template and count (#7935), and actors drop their death item (#7809). AI drops stale state on knock-out (#7865) and flight (#7864); a restrained actor and a conversation partner stay put (#7863, #7852); an outdoor actor's cell comes from where it stands (#7862), and navmesh points no longer match the floor above or below (#7851). The player's combat trace is apart from NPC strikes (#7853), and the FO3 / New Vegas player's skills follow SPECIAL (#7805, FORMAT_MAJOR 160). Downed essential Starfield actors get up (#6259), a crippled arm weakens hand-to-hand (#6943), scripts can remove reputation (#7878), and `XTNM` is read as a teleport message (#7876).
- **Shipped PRDs and parsers** — worker pool (`46df3f588`, #7795, #7796) and cell-placed skinned meshes (`a0473e723`, #7536) shipped; hair Phase 1 classes hair on the canonical material (#7775); SpeedTree's Phase 2 got its go (`42dad6208`). The Papyrus decompiler's merges and string and product costs are bounded (#7812–#7814, #7845). Interior cells merge in a fixed order (#7875), and the decode table, Starfield OMOD and Skyrim item-menu fields were corrected (#7872–#7874).
- **Audit, refactors and CI** — the 2026-12-07 audit suite's reports and its 133 issues were checked in (`627729f0a`, `f2548f97d`); large files were split and duplicated rules merged (#7915–#7925). Mod-host, launcher and console fixes landed (#6938, #7748, #7750, #7751, #7755). CI emits line tables only, runs CodeQL weekly and builds the test suite once (`dc1b857ae`, `4c6f8b23d`, `0f2156f7c`). Unfinished movement work was swept into `d20818e7c`, backed out (`6dbcdc122`), restored behind stubs (`3a55822de`, `7d3f5d179`) and is still being wired (`2d7c13c83`). At this close, five audit skills dropped four symbols that the code renamed, and eight skill sentences stopped calling closed issues open.

Net: tests 14 259 → 14 367 passing, 0 failing, 580 ignored; Rust source lines 1 088 595 → 1 097 329 (+8 734), 2132 tracked files (+18), 7594 issue directories (+148). No bench refresh: the record is 530 commits old (R6a-stale-24).

## Session 125 — "Modern Times": crafting reaches Fallout 3 schematics and the Fallout 4 workbenches, background work moves onto one pool, and the hair census runs before any hair shading  (2026-12-05 → 2026-12-06, `9d9312edf..4610572f0`, 139 commits)

Several sessions ran side by side again, each on one PRD. Crafting finished two phases. The new worker-pool PRD and the hair-shading PRD went to ACTIVE, and reference lighting built its Phase 4b. The rest of the window fixed defects that running the engine had shown.

- **Crafting** (#7654) — Phase 1 published its latency, work and load-cost figures (`d281ce748`), New Vegas' installed recipe menu is fed (`d94e16b6f`), and a `ShowMessage` answer reaches `GetButtonPressed` (#7772). Phase 2 closed: Fallout 3's schematics are made through the crafting transaction and a mod's schematic wins (#7657). Phase 3 closed: stove recipes, the modification bench, junk breakdown with returned surplus, crafting stats, and weapon damage and armor weight that follow installed mods (#7658). The rule for combining those rows is accepted at community level (#7788). Fallout 76 left the crafting scope (`38e75ee29`).
- **Worker pool** (#7789) — PRD ACTIVE, a census and measured noise floor, then one engine pool that runs the legacy specular mask (#7792), texture promotion reads and terrain height maps (#7794). Engine-generated maps upload whole (`716cb30cf`). Phase 3 is #7795.
- **Lighting** — FO3 and New Vegas specular masks set roughness and metalness per texel (#7787); interior loads know the game before their references spawn (`dbcf9425b`). The A5 reference had read its normal map as colour and was re-frozen on a linear one (#7671), and the shadow filter stopped writing half-float storage noise (`b952444d1`).
- **Blended surfaces** — lit blends use their authored alpha (`2ced91b23`), carried into ray and volumetric coverage by `87cd4ce46`, which its title does not say. That commit also records an exterior-shaft failure on the Oblivion view; it needs a new view named (#6726). #7767 stays open.
- **Hair** (#7773) — Phase 0 closed with the census, labelled card sample, derivation prototypes, design and baselines, before any engine code (#7774); the PRD reached revision 11 on `main`. NPC hair takes the record's `ICON` where the NIF's texture is in no archive (#7780).
- **World, saves and tools** — XYZ-Euler rotation keys had been imported inverted (#7768); arriving through a door faces the authored heading (`f4736ca7a`); a vanished form-less entity no longer refuses every later save (#7770). Driven skinned placements are reported and gated (#7742), launcher and install-detection faults were fixed (#7752–#7754, #7771), and the sneak in-game checks closed (#6935).
- **PRDs and upkeep** — the VATS PRD took review round 5 and its text was approved (revision 13). Dependencies were updated, wasmtime moved 49 → 51 and the MSRV to 1.97 (`302a0952d`, `2c67d2e88`). A snapshot test failed on `main` for part of the window after installed mods became a required field, fixed by `0d194557b`. At this close, three audit skills were corrected for the crafting phases.

Net: tests 14 166 → 14 259; Rust source lines 1 080 446 → 1 088 595 (+8 149), 2114 tracked files (+25), 7446 issue directories (+8). No bench refresh: the record is 389 commits old (R6a-stale-23).

## Session 124 — "Tenet": gameplay gets an optional fixed tick, VATS plays its queue back, crafting reaches the vanilla Skyrim cases, and the Papyrus reader is rewritten clean-room  (2026-12-01 → 2026-12-05, `400d43205..e3db6b139`, 243 commits)

Several lines of work ran side by side in one shared checkout. Natural movement, VATS and crafting each moved from design into running code. A legal pass removed material the project should not carry and replaced the one derived component. The rest of the window drained audit findings, mostly AI, legacy-mod support and the exterior.

- **Natural movement** (#7436, #7437) — baselines for capsule routes, pre-tick response and presented pose across five games, an opt-in 60 Hz gameplay scheduler (`1164ffd16`), camera and actor interpolation, and movement manifests that replay on fixed ticks with scheduled streaming and interior arrivals. The character-movement PRD took review rounds 2–6.
- **VATS** (#6647, #7725) — playback lands the confirmed queue attack by attack, picks authored camera paths, animates attacker and target, applies shot time scales and fires automatic bursts; AP perks are wired (`db042e899`). Most authored camera paths had been unreachable (#7725). Attacks queued on a dead target are dropped (#7727). #6647 stays open; the PRD's revisions 7 and 9 were approved.
- **Crafting support** (#7656, slices 3–13) — a bench's `WBDT` decides what it does, an unreadable condition blocks its recipe, New Vegas outputs arrive silently until commit, the page previews, confirms and says why a recipe is blocked, a mod's recipes and stations win, preflight gained a crafting section, and tests cover save/load, an owned New Vegas fixture plugin and the vanilla Skyrim cases over the installed masters. Retail traces are filed as #7760–#7766.
- **Legal and clean room** — added [LEGAL.md](LEGAL.md), removed the SDK-derived docs and decompiled game scripts (`621f56e3f`), disclosed what was determined from game executables, and rewrote `crates/pex` clean-room (`13831994c..2269e83b6`). Music rules now cite a document or are labelled engine choices (#7332).
- **Memory residency** (PRD ACTIVE) — Phase 0 baseline and designs, then the `mem:` report, per-owner heap profiles and a bounded upload queue. The allocator return became opt-in after it failed the frame-time gate. A reloaded texture reuses its bindless slot, where every reload had taken a new one until none were left (#7724), and dead mesh slots no longer grow host RAM (`a3dd81d12`).
- **Trees and skinned statics** — generated `.spt` geometry draws behind a preview setting, grows off the main thread and sits under a resident-memory cap (#7756, #7757 fixed after it). Cell-placed skinned meshes that a sequence or graph drives now bind (#7741, new PRD), and Fallout shapes with only a material no longer draw as white boxes (#7743).
- **Legacy mods and extensions** — preflight, the ObScript VM, the conformance runner and its corpus rates were corrected where they overstated what runs or what was measured (#7621, #7622, #7624–#7627, #7632, #7646–#7650). Deferred world commands are applied and attributed per callback (#7633–#7635), extension state behaves across a load and a package update (#7651, #7652, #7744), retained rows count against budgets when written (#7745), and a launcher Play or a generated `--game` argument no longer overrides the imported profile or typed archives (#7746, #7747).
- **AI and actors** — one detection range for hostility and stealth (#7689); incapacitated and restrained actors stay out of crime, combat and discovery; package, greeting, Find and corpse state survive saves and respawns (#7690–#7710); and the package census now counts what spawn installs (#7734, #7736).
- **World, renderer and data** — exterior LOD moats count only cells with authored coverage and the capture matrix stops reading the developer's settings (#7582–#7588); weather bootstrap and release fixes (#7572–#7574); reflection and environment-term parity (#7370, #7372, #7380, #7384, #7525); two NIFAL roughness fallbacks (#6816, #6818). A FormID past the master list is read as the plugin's own (#7329), a cell with a stale precombine renders from its placed references (#7615, #7731), and Skyrim quest fragments honor their log-entry conditions (#7714).
- **Gates and upkeep** — six acquisition sites were back in one lock order after the detector failed 13 tests (`d6e2f30e5`). Fixes #7728–#7736 and the incremental audit's #7756–#7758 landed, the 2026-12-05 tooling audit was filed, and the audit skills were re-synced (`012202455`). At this close, four audit skills were corrected for #7332 and #7735, and six closed issues got the commit citation they lacked.

Net: tests 13 922 → 14 166; Rust source lines 1 063 623 → 1 080 446 (+16 823), 2089 tracked files (+41), 7438 issue directories (+46). No bench refresh: the record is 248 commits old (R6a-stale-23).

## Session 123 — "Ratatouille": crafting gets a transaction and the first two title paths, the legacy-mod preflight drains its audit, bone-palette packing ships, and the bench of record shows HEAD slower  (2026-11-30 → 2026-12-01, `0e5fcd3bf..ada8afe7d`, 120 commits)

The session had three drivers. The crafting-support PRD went from review to ACTIVE and began building. The new `/audit-mods` and `/audit-ai` skills filed two batches of findings (#7590–#7613 and #7678–#7688), and most were fixed here. The bone-palette PRD ran from approval to shipped in a day. The bench of record was 2350 commits old, so it was refreshed against a same-machine control, and the control showed a slowdown that nothing in the window explains.

- **Crafting support** ([PRD](docs/prd/crafting-support.md), #7654) — the PRD passed seven review rounds and went ACTIVE (`197f133ec`). Phase 0 (#7655) checked in the design, corpus and census (`7a4926304`), the per-title gates and a measured baseline (`effce30ca`), and sourced each title's rewards and interim rules (#7666, #7665, #7669, #7667); recipe condition coverage was measured for Fallout 4 and Starfield (#7663). Phase 1 (#7656) landed the shared transaction, an indexed station query and a cached page (`97cdf0ea6`), New Vegas recipes as typed records and shared stations (`e9e97856e`), and a bench script's `ShowRecipeMenu` opening its category page (`a83e1eb58`); `crafting-fnv.sh` is armed.
- **Legacy mod compatibility** — preflight scans the scripts a record embeds, classifies unexplained script calls and namespaced scripts, and judges whether an archive opens by identity (#7600–#7605). The mechanism catalog marks N6, N7/N8/T8, N2/T1/N1, A3, the plugin-slot ceilings and Starfield Scaleform replacements as unsupported or not built (#7606–#7613). Load-order import places masters first, activates before it writes, reads `MAST` names as UTF-8 and matches Vortex staged files without regard to case (#7594–#7598). A profile's Creation Club archives reach the script provider (#7591), and `--write` refuses another game's boot request (#7597). The two new audit skills landed (`f92c0bd0d`).
- **Bone-palette packing** ([PRD](docs/prd/bone-palette-packing.md), #7672) — approved, activated and shipped (`cc75f06a8`). Phase 0 measured the bound-bone distribution (#7673), Phase 1 measured padding and applied the Q3 gate (#7674), Phase 2 copies bound bones only (#7675), and `skin.coverage` counts an unchanged-pose skip as covered (#7711). `MAX_BONES_PER_MESH` stays 144, and the six Fallout 76 flags that bind 153 bones are documented (#7677, the owner's call).
- **AI and actors** — the NPC default package list is read beneath `PKID` (#4137). A relocated actor keeps its authored placement and Travels home (#7688), a repeat move inside its cell respawns its body (#7687), a traveler loaded mid-route chooses its load door again (#7686), and a struck actor turns on its attacker or runs if Cowardly (#7678). The AI audit's six findings were fixed (#7680–#7685, `813c392c6`, `94fd6019a`). Jail goods and dropped items keep their state (#7561, #7589, #7546, #7560), and sneak speed, barter price paths and Skyrim fallback speech morphs were corrected (#7551, #7550, #7549).
- **Menus, renderer and world** — Fallout's installed VATS menus are wired (`84ad689ac`), the operator overlay names itself as Skyrim's console fallback (`560a2df83`), and an open mod config page closes on Escape (#7548). Water normals tile by their own UV scale and water patterns move by an integrated drift (#7567, #7563), the precipitation overlay integrates its motion on the host (#7566), one `.dtl` level draws where coarser files cover a finer one (#7568), and no distant water draws where the worldspace sets No LOD Water (#7581). Terrain vertex readers are gated on geometry residency (#7562), and exterior reference rungs keep no medium (#7148). The reference-lighting PRD took its round-8 review (rev 52).
- **Gates and upkeep** — smoke gates stop only the engine they launched (#7631, #7660), a busy debug port is refused (#7554), the strict NIF lane fails when an archive is missing (#7553), and `--screenshot` and `--linear-capture` exit with an error when they write nothing (`679972c2e`, `7866c740d`). W2's hold fails when a settled float leaves the water (#7570) and the terrain seam exemption is measured (#7569). The tech-debt findings #7555–#7558 and the doc fixes #7508 and #7509 landed, and the audit skills were re-synced (`c9d7b2cb6`). At this close, `audit-scripting` lost a reference to a deleted helper.
- **Bench of record** (`ada8afe7d`) — refreshed at `6805b264b` with a same-machine control of `d9a201c71`, both on rustc 1.100.0: 75 runs each, no rejections. HEAD is slower than the control on four of five scenes, +3.8% to +19.1% TAA and +8.9% to +27.0% FSR Quality (Cornell TAA is −3.0%). The ray tier is unpinned and entity counts moved on three scenes, so the cause is open (R6a-regress-24).

Net: tests 13 770 → 13 922 passing (+152), 0 failing, 541 ignored. Rust source lines 1 055 222 → 1 063 623 (+8 401), 2048 tracked files (+6), 7392 issue directories (+161). The bench of record is current at `6805b264b`; HEAD is 2350 commits past the record it replaces.

## Session 122 — "Trading Places": each game's own inventory, container, barter, rest, pause, level-up and console menus run on their installed files, the tree generator grows trunks, branches and leaves, Hand Equipment ships, and three audits drain  (2026-11-28 → 2026-11-30, `92161bf47..e6900ece9`, 132 commits)

Most of the session went into the game-UI wave tracked by #7042. The goal was to run each game's own installed menus in place of the native fallback pages, for every menu the engine can feed. Two other lines ran beside it. The SpeedTree PRD left its survey and began generating geometry. The Fallout 4, concurrency and tech-debt audits filed issues, and the session fixed them.

- **Installed game menus** (#7042, M48) — Fallout 3 and New Vegas browse inventory and containers on their own documents, with the quantity dialog and exact-row transfers (`7cc86db1b`). They barter on `barter_menu.xml`, priced from the Barter skill, the game settings and item condition, and a deal settles both inventories and the caps together or not at all (`edf8ad551`). Both run on the item data now decoded: `COED` condition, quest-item and non-playable flags, service flags, the `XMRC` merchant container (`648b5935e`). Oblivion feeds its inventory, container, quantity and dialogue documents and its message boxes (`8f625c39c`, `d7659d787`, `83a4eb7cf`). Skyrim drives its inventory, container and barter movies, offers the generic merchant reply from its authored conditions (`c94298a83`, `GetOffersServicesNow` in `955e9676e`), renders illustrated books (`aba7148b2`) and runs its console movie through the engine's command registry (`7041826ac`). Fallout 4 browses containers on `ContainerMenu` (`21171d5f2`). Installed rest and loading screens (`11f7b4210`), the Fallout `StartMenu` pause menu (`50df32cfd`) and Fallout level-up, whose choices survive a save and reload (`e6900ece9`), finish the wave. Nested `ImportAssets` and installed glyph tables load intact (`eff86eadb`, `fafdb744b`). Per-game counts are in ROADMAP's menu column.
- **Dialogue, voice and music** (#6670) — New Vegas speech drives FaceGen mouth targets from the authored lip curves (`2df22df96`), and Fallout 3's lip timing fields decode (`b6449ff48`). Skyrim speakers stay visible behind the menu (`8c10bfd93`), and actor base voice overrides reach dialogue and its conditions (`35d08f983`). Mod profiles find Scaleform in the base game's archives (`cc0aec54d`). Papyrus `MusicType` requests follow authored priority and end with a save load (`fdd2c34a6`), and a gate checks Skyrim mod xWMA playback (`36956cb52`, #7416).
- **Trees** ([PRD](docs/prd/speedtree-geometry.md), #7445) — Phase 0 closed (#7446), with corpus surveys and the first limits (PRD revisions 17–18). Phase 1 decoding closed (#7447). One reader now walks every `.spt` with typed curves and levels (`136fd0f07`), a census reports each tag's parameter state (`ee8a9f658`), and `TREE`'s `SNAM` and `CNAM` turned out to be SpeedTree seeds and named tree data (`348201597`). The Phase 2 generator (#7448) grows trunks and branches (`2d106d100`) and places leaf cards (`0c7bf4dc4`). It is compared with each tree's reference billboard (`23eac7441`) and picks its uncertain readings on the tuning set (`8952b87a8`). No engine code calls it yet, and ROADMAP gains a SpeedTree table. The Oblivion tree ring's render cost was measured and accepted (#7432).
- **Actors and hands** — unkeyed transform components keep the interpolator's stored pose (#7455). Partial Fallout idles layer over their base clip (#7456), walkers resume after scripted idles (`7cf4e0079`) and Fallout chargen plays the player package idles (`f7da2b3d6`). A stuck walker takes the pathgrid (#7464), a scripted `Enable()` builds a disabled actor without a reload (#7465), and legacy seat poses face the actor's way (#7485). Rest and quest progression were unblocked across profiles, with a Ghost Town Gunfight gate (`1ffe8a959`). The [Hand Equipment PRD](docs/prd/hand-equipment.md) shipped (#7397): held torches burn for their authored duration and light from the animated left hand (`b1756759e`).
- **Renderer and world** — SVGF no longer lets a new sample raise its own firefly cutoff (`9cb696e3a`). Frames with no live fire box bind a march-free composite (#6838). The local grid skips empty irradiance writes and collects statistics only on request (#6839, #6840), and the underwater march reuses clip-space rays (#6486). M55's acceptance and aperture measurements are recorded (`8a591e363`). Oblivion exterior cells without `XCLC` are recovered from their exterior group labels (#7452), and partial `CELL` / `DIAL` / `WRLD` overrides inherit what they leave out (#7275). Texture streaming's A10 soak passed once (#7417, `f70b9fdfe`).
- **Audits and upkeep** — the 2026-11-29 Fallout 4 audit (`5c25c9e0e`) filed #7540–#7545, all fixed here. The concurrency audit's guard-overlap and scheduler-access findings were fixed (#7467–#7480). Tech-debt fixes split large files, shared helpers (A* across graphs, BLAS triangle storage, one memory barrier) and corrected docs (#7489–#7504, #7510–#7524). Source scans were classified (#6686), real-data tests now report missing data (#7532), and the skipped gates run again (#7533). The launcher saves an added install when it is chosen (`3364fccc0`), and the README explains the game library. A crafting PRD was proposed (`9ce918167`). At this close, the stale audit-skill references were re-synced, and the README was trimmed back under its line ceiling.

Net: tests 13 605 → 13 770 passing (+165); 538 ignored. At HEAD, 2 tests failed: the README line ceiling, which this close fixes, and `menu_registry`'s Skyrim `Console` page from `7041826ac`. Rust source lines 1 033 381 → 1 055 222 (+21 841), 2042 tracked files (+49). No bench re-run; the bench-of-record is 2233 commits old.

## Session 121 — "The Tree of Life": xWMA decodes in process and Skyrim and Fallout 4 get their music, Starfield surfaces gain opacity, roughness and metalness, and real 3D trees get an approved plan  (2026-11-24 → 2026-11-28, `a752b065c..18b998998`, 89 commits)

Several lines of work ran side by side. Two gaps that needed content decoding closed far enough to use: Skyrim and Fallout 4 music and Fallout 4 effects used a codec the engine could not decode itself, and Starfield's database materials supplied textures but not coverage or surface response. The owner also reported that `.spt` trees drew without trunks on Oblivion and as bare twigs on Fallout, and chose to generate real trees instead of only fixing the stand-in.

- **xWMA audio** ([PRD](docs/prd/xwma-audio.md), #7411) — a `byroredux-xwma` crate builds a pinned static FFmpeg `wmav2` decoder, fetched and checksummed at build time (#7413, `04c6eef82`). Effects decode through the static loader, Fallout 4 gains default footstep and splash sounds, and `.fuz` voice lines no longer need a host `ffmpeg` (#7414, #7415). A one-frame-per-call patch bounds streaming memory (`48cbb59a1`). Loose-only sound providers now serve dialogue and effects, with lip sidecars (`b0ec4389d`). The phase issues #7413–#7416 stay open.
- **Skyrim and Fallout 4 music** (#7416) — authored location and battle music plays through the shared controller, with MUSC priorities, fades and ducking, playlist flags, layered palettes, finite loops and combat finales (`0ee86586a`, `5aec22811`, `25d12ae76`). The commits record live-backend checks of exterior playback and the combat takeover.
- **Starfield materials** ([PRD](docs/prd/starfield-material-maps.md), #7419) — the census and role contract, then opacity on every coverage test, so cutouts no longer draw as solid cards, then roughness and metalness on visible and traced hits (#7420, #7421, #7422). Ambient occlusion remains (#7423). #3398 closed.
- **Renderer** — material parallax marches height as depth (`4ed8103f6`); sunlit ground replaces sky colour below the horizon in diffuse sky ambient (`b2843ee62`); each grass blade has its own root angle, not judged on screen (`0392c0d1e`). Texture streaming counts reads in flight, evicts one level at a time and sets its budget before the first pass (#7417, still open). Volumetric lighting's `env.health` names its engine choices (`573728a04`), and content shaft contrast is met at five named views, with and without the haze floor (#6773, `da5dc1604`, `8966acb7a`).
- **World and distance** — a cell's default water height now inherits the worldspace's, restoring bodies of water that read as dry (`8cd684e10`); Skyrim placements replace the model root, which repairs the Bannered Mare's kitchen floor (`c9e705a74`). Fallout 3 distant trees retire per cell, geometry-pool reserves charge only their unused part, only drawn object quads count as resident, and FO3/FNV LOD blocks are cut out, holed at the resident edge and shaded from their own normals (#7431, #7433, #7434, `8a6fe63ff`, `676d79960`).
- **Actors and combat** — FO3/FNV bodies no longer turn 90 degrees sideways (#7444, with an incremental audit that caught the first fix dropping model-sequence poses); walkers and the player body turn front first (`fc766e09f`); a walker is lowered back onto ground that bends away under a step (#7454); Oblivion head parts mount on the head bone (`59c9409c2`); the Find smoke gates gamblers who are enabled on a fresh load (#7453). Skyrim physical blocking applies its damage reduction from the authored hand equipment (`1ec097d90`).
- **Trees** ([PRD](docs/prd/speedtree-geometry.md), #7445) — approved and active. Phase 0 so far: a census that walks all 159 vanilla `.spt` files to their last byte, record, placement and reference-billboard censuses, and a tuning / held-out species split. The billboard census showed that per-tree outline limits reject the original's own near-twins, so the owner replaced them with automatic per-tree checks, owner review of each model and a set-wide recognition target. The stand-in quad now uses each tree's whole-plant billboard, not its leaf sheet; no engine capture has checked it (`50abc1c22`).
- **Plans and upkeep** — the [character movement PRD](docs/prd/character-movement.md) was approved and activated (#7435) with a rerunnable locomotion clip census. Review rounds moved the texture streaming, game UI, distant LOD and volumetric PRDs forward. CI failures left by the xWMA work were cleared (`7377b6b7d`), and the audit skills were re-synced (`18b998998`).

**Net:** tests 13 440 → 13 605 passing (+165), 506 → 517 ignored, 0 failing, on a clean checkout of `18b998998`; tracked `.rs` lines in `src/` directories +9 511 (1 023 870 → 1 033 381). No bench was re-run.

---

## Session 120 — "The Sword in the Stone": Skyrim hand-equipment acceptance (2026-11-24, `ba14baeeb..54d314395`, 3 commits)

The hand-equipment follow-ups checked that the same authored slots drive the inventory, NPC loadouts, saves, and Papyrus. The live trap trial exercised the equipment check on a placed Skyrim reference.

- **Hand state (#7397).** Authored slots control player and NPC equips. Fixtures pin dual-wield eligibility, cell eviction, shield and guard reads, spell overrides, and restoration when the plugin order changes (`9f9efec2f`, `76809cd6f`).
- **Trap scripts (#7403).** Papyrus reads applied magic-effect keywords, receives model-phantom crossings, and advances authored destruction stages. The Bleak Falls smoke checks the stock torch and the torch and sword with the equipment gate enabled. The enabled torch requests the original explosion and resets the pool. A stock gas trap confirmed the hand check with authored settings (`54d314395`).

The workspace has 77 more passing tests than at the Session 119 close. Live Skyrim block reduction follows the CHARAL dependency. [Compatibility matrix](ROADMAP.md#compatibility-matrix)

---

## Session 119 — "The Adjustment Bureau": the Mod Configuration Menu host serves SkyUI, MCM Helper and Fallout 4 menus on a native page, a live load follows the session's plugins, Skyrim's hands hold what the equip slots say, and the concurrency and renderer audits drain  (2026-11-23, `070e124d2..01d576da1`, 76 commits)

Session 118 closed mid-afternoon with the legacy-mod record layer folding and four audits drained. This window carried the Legacy Mod Compatibility PRD into its script-facing surface, its save model and its scale targets, took the hand-equipment PRD from approval to a shipped first phase, and ran fresh concurrency and renderer audits and fixed nearly everything they filed. The largest single piece was the Mod Configuration Menu (LMC-UI-002, catalog row U2): script extenders are what most configurable mods lean on, the PRD promises their script-facing surface without the extender binaries, and the MCM was the most-used piece still missing. It went from a design to five shipped slices. Two sessions shared that work: one took slices 1–2, the other slices 3–6, coordinating file by file in one checkout. Every front end draws on the same native page, and each format's rules come from its published source: SkyUI's wiki, MCM Helper's MIT source, and Fallout 4 MCM's author wiki. Fallout 4 MCM's unlicensed plugin code was not read.

- **SkyUI (slices 1–2)**
  - Quest scripts receive `OnInit` once per save (`f8b606245`).
  - An engine `SKI_ConfigBase` and `McmHost` model shadow SkyUI's and dispatch state options as SkyUI does. Config scripts register again after every load, and `ShowMessage` blocks (`ce0f153ce`).
- **Native page (slice 3)**
  - `crates/native-ui/src/mcm.rs` draws the mod and page list, the two-column option grid and every dialog (slider, menu, colour, key map with unmap, input, message). It is reached from the pause menu and draws only listed engine words (`e843fb09f`).
  - The binary adapter feeds it from `McmHost`, translating `$` keys through the Scaleform table installed for the page (`8bc1dcbea`).
  - A script message box raised while the page is open shows on it (`8c2a321b2`).
- **MCM Helper (slices 4, 4b)**
  - Engine `MCM_ConfigBase` and `MCM` lay pages out from `config.json` with mod-setting, script-property and global value sources, group conditions and checked actions (`e6b3615ad`).
  - Settings live in one INI per mod per game and named profile (`--profile-name`, which a boot request's `[mods] name` sets). An earlier install's file is read but never written. These were the owner's decisions.
  - `keybinds.json` hotkeys bind through key maps and run on a key press. The scancode table is now the full DirectInput keyboard set (`7e152fe9b`).
- **Fallout 4 MCM (slice 5)**
  - Menus are found by their `MCM/Config/<mod>` folders, laid out by FO4's control names (button added, image left out, failed groups hidden), and need no config script.
  - The VM serves F4SE's `RegisterForExternalEvent`, so `OnMCMSettingChange`, `OnMCMMenuOpen` and `OnMCMMenuClose` reach listener scripts (`d18f2e665`).
- **New Vegas MCM (slice 6, designed)**
  - The owner chose an engine stand-in for MCM and NVSE string variables in the ObScript VM.
  - NVSE's byte forms will come from real plugins (source aligned with compiled bytes), not from a GPL reimplementation's stated layout. MCM.dll's undocumented commands are declared gaps, not taken from a disassembly.
  - Building waits on the MCM Guide and NVSE-compiled plugins, because published scripts already disagree with secondary notes on trait addresses (`4ba0357fd`).
- **Legacy mod compatibility (#6670), beyond the MCM**
  - Sub-records no parser decodes are kept as opaque bytes with their plugin. A probe measured which tags each parser reads, over six games (789 entries in `data/decoded_subrecords.toml`; LMC-REC-010, `55f4f8bee`).
  - Phase 7 slice 3: the six ledgers restored before the cell reload save stable FormIDs, so a live load reloads the session's own plugins and reports removed, added and reordered mods (format v147, `c50456a03`). A headless FNV gate, `lmc-profile-change-save.sh`, loads a save across removed, added and swapped generated plugins (`901d899e7`). A save made in a removed mod's cell loads into Oblivion's documented safe cell or the session's location (`dfd9bfd5a`), and a load that drops a removed mod no longer tells the player "Load failed." (#7367).
  - Scale, measured: the fold is linear per record, with its two quadratic steps removed (LMC-PERF-001/-002, `e4a03118b`). An asset lookup is one index probe whatever the archive count; at 400 archives a miss had cost 64 µs and opening the pool 21 s (LMC-PERF-003, `ae0a768f7`). A 1,000-plugin profile with paired archives activates in 0.35 s once archive pairing was made linear (`d480e0a98`).
  - Audio: catalog row A7 is split because no `.xwm` decodes, which leaves Fallout 4's 6,463 xWMA effects and all Skyrim and Fallout 4 music silent (LMC-AST-009, `16371d7e5`). The xWMA decoder PRD has its first draft (`5af062338`).
- **Hand equipment** — the PRD was approved, Phase 0 settled its verify items from a raw scan of the masters' equip slots (`7cf76c217`), and it went ACTIVE. Phase 1 shipped: the EQUP slots and the ARMO ETYP are read, `EquipmentSlots` gains a left hand (format v148), and `GetEquippedItemType` / `GetEquippedWeapon(true)` run. Scripted references the VM runs on Skyrim.esm go from 15,839 to 16,299, 84.0% (#7398, `50e8e7712`).
- **Papyrus VM** — a native wave ranked by the coverage census: `IsLocked`, `GetOpenState`, `GetParentCell`, another reference's `GetState`, `IsCommandedActor`, `GetEquippedShield` (`32dca0c93`). Also `SetScale`, `SetRestrained` (a restrained actor walks no package) and `MoveToNode` (`d349856b2`). A message-box wrapper called for its value waits for its answer, and a quest's scripts reset as it starts (`ba9f1e304`).
- **Concurrency audit** (`cdb6009dc`; one MEDIUM, six LOW, all fixed)
  - The MEDIUM: a discarded frame left a never-built terrain-patch BLAS marked refit-able. The record now stages each entry's prior content, settled beside the skinned state after submit or rolled back on a discard (#7360). A stage left unsettled is handed back at the next record (#7373, from the renderer audit).
  - The terrain-tile dirty flag survives a failed or discarded copy (#7361). Drifted exclusive access rows were scanned and completed (#7362, #7363), the patch pass and patch-BLAS teardown pinned (#7364), the settled lock-pair directions recorded (#7365), and boot now sweeps the soundtrack and `.fuz` temp files a dead process left behind (#7366).
- **Renderer audit** (`42ebc92e3`; one MEDIUM, 23 LOW, 20 fixed)
  - The MEDIUM: the traced sky-occlusion ray treated alpha-tested cutouts as solid quads. It now walks them alpha-aware (#7369).
  - Per-frame SSBO overflow warnings fire once per episode for lights, instances, previous models and indirect draws (#7385). Each Cornell reference rung refuses a view past its own count (#7387). `far_sun` and four more GPU brackets reach the overlay rows and the hitch line (#7386). The memory budget ledgers the dead-span credit's host peak and the terrain-patch pool and readback (#7374, #7375).
  - The rest pin contracts or correct docs (#7371, #7376–#7379, #7381–#7383, #7388–#7392). Four stay open: #7370 and #7372 need a GPU measurement; #7380 and #7384 need a decision.
- **Docs and audit tooling** — the audit skills were re-synced against `d3b8acb4a..901d899e7` (`33a9b939f`) and again for two renamed tests (`8c62d0eae`). The README and feature matrix caught up to Session 118 (`c34733787`, `693081ef1`).

Net (counted at `01d576da1`): tests 13 125 → **13 363 passing, 0 failing** (504 ignored; the first full count since Session 117). Rust source lines 1 000 406 → 1 012 651, total lines 1 062 237 → 1 074 582, `.rs` files 1920 → 1944. Save format v146 → v148. MCM: three front ends on one native page, each pinned by end-to-end VM tests on generated config scripts and by click-driven page tests; PRD revisions 32–35, 37, 39 and 41 record the slices, with no live run against a real SkyUI, MCM Helper or FO4 MCM mod yet. No bench was run; the bench-of-record is now 1966 commits old.

---

## Session 118 — "Heat": terrain displacement closes stage 4.3 and re-measures itself, the console reads FormIDs as hex, the FO3 audit lands clean, and four audits drain their findings  (2026-11-22 → 2026-11-23, `3bdc0f7f0..070e124d2`, 96 commits)

Session 117 left terrain displacement at stage 4.3's selector, the console parsing FormIDs two ways, FO3 unaudited since 10-31, and the scripting, gameplay and save audits freshly filed. This window finished 4.3 and spent most of its effort re-measuring it, found that two numbers in its own write-up were wrong, fixed the console's FormID parsing, audited FO3, and drained four audit bundles. Several sessions shared one machine, and one run lost a pose to a memory stall from a concurrent build.

- **Terrain displacement (TSD-4), stage 4.3 done** — the march covers only the residual depth the patch geometry does not carry (`GpuTerrainTile` 224 → 240 bytes, `d4fcb4c69`); amplitude, range and the fine-detail threshold are registry settings (`f217a4619`), Low turns the patches off (`27616fa01`) and Medium raises the threshold to 512 px² (`d967530d5`). Measured, in `terrain-displacement.md`: the range is not a cost lever (§8.7); coarse-only costs 0.15–0.4 ms less at 480 lines and shows no visible loss (§8.8); the "960-line" runs rendered at 696 because the monitor clamps the window, so 512 px² is all-coarse at 480 lines only (§8.9, `c6dddb14e`); and at ~1000 native lines it selects the default's squares (§8.10) while forced all-coarse saves about 0.3 ms and softens the near stones (§8.11). The stage review (#7221) is still open.
- **Console** — `weather.force` and every FormID argument read as hex, bare or `0x`-prefixed; plain numbers stay decimal and a guard test names them (#7333, `5dd11d9f6`, `9b8fffed2`).
- **FO3 audit** (`7d9226ca0`) — no regression from 287 commits; the NIF, BSA and bhk lanes green. Three LOW findings fixed: the declined-INFOs pins re-set to the real data (#7357), the chargen default follows the rules profile instead of the game kind (#7359), and BSA folder-hash mismatches are counted in every build with the DDS and hash censuses pinned (#7358).
- **Legacy mod compatibility (#6670)** — `plugins.txt`, MO2 profile and Vortex deployment import (`7a1eb8c64`); deleted cells, statics and pack-ins leave the merged index (`422e2bd6f`); cells sharing an editor ID both survive (`ea92b885d`); the conflict report names the owning carrier (`0b4152b92`); a headless preflight classifies a mod's files by the mechanism catalog (`88f6e3d25`); the fold conformance runner and a raw-record oracle (`2424ef88a`, `90a6770bd`); melee reach and the skill-rank curve read the load order's GMSTs (`c4425799a`, closing #7335); mods' translation files, menus, fonts and HUD textures layer over the vanilla UI (`710f14e19`, `943e6fbd2`); mods' loose sound, scripts and `Data\`-prefixed paths reach the engine (`9726ce791`).
- **Audits drained** — ECS lock orders (`f3c78ac2f`, `fad27f4fe`); the scripting audit's remaining fixes (#7296, #7300, #7303, #7304, #7307, #7308, #7313); the gameplay audit (#7337–#7345); the save audit (#7346–#7355), with a script-set player class saved with the character (#7348, format v144) and saved FormIDs becoming stable identities (`49f58723c`, `013d128a4`, `070e124d2`, format v145; `49f58723c` pushed conflict markers that `013d128a4` resolved); the audit skills re-synced (`6eee0c63c`).
- **Oblivion skill-use rules** — re-sourced from the CS and UESP (#7331) and the two executable-only rules settled (#7310).
- **PRD sweep** — reference-lighting rev 51 (L1–L3 at S3), perk entry points rev 8.

Net (counted at `070e124d2`): tests not re-run this close (13 125 at Session 117; the machine was under memory pressure). Rust source lines 993 340 → 1 000 406, total lines 1 055 092 → 1 062 237, `.rs` files 1907 → 1920. No bench was run; the bench-of-record is now 1890 commits old.

---

## Session 117 — "The Shipping News": three Oblivion player PRDs ship, M-LIGHT closes sky IBL, terrain displacement reaches the TLAS, the legacy-mod record layer folds, and a PRD review sweep brings five documents back to HEAD  (2026-11-20 → 2026-11-22, `aca40315e..3bdc0f7f0`, 286 commits)

Session 116 left the Oblivion player's casting, archery and skill-use leveling built but not shipped, M-LIGHT Phase 4 at its entry, terrain displacement at a spike, and the legacy-mod PRD's record layer unstarted. This window shipped the three player PRDs after re-measuring their exits, closed M-LIGHT's sky IBL phase, took terrain displacement through two stages into the TLAS, built most of LMC Phase 1, and ran four audits and a PRD review sweep that found several ACTIVE documents describing code from before their own phases.

- **Oblivion player PRDs ship** — player spellcasting SHIPPED (#7077) after its last tests: a `SCIT` real-data school test (`c5abfd7fc`), the smoke's Touch-at-a-container leg (`4dbcbfa7e`) and the owner's arrow cycle keys (`f8384d0c8`); player archery SHIPPED (`6bb8ae3b4`); skill-use leveling SHIPPED after review round 3 and a re-measured exit (`e582510c9`). Oblivion's rules now read the load order: level-up bands (#7196), regen (#7197), Health and Magicka multipliers (#7198), damage terms (#7199), leveled gear at the actor's level (#7193), Resist Normal Weapons (#7195), banking that stops at a current 100 (#7210), Sneak that banks only with someone in detection range (#7294), and every level's flavour text (#7209).
- **M-LIGHT** — Phase 3 closed (#6603, `a2f3e9b69`); Phase 4, sky IBL, closed (#6604, PRD rev 50): the split-sum sky probe, traced sky-specular occlusion, the sun counted once, π-scaled light-loop specular and the portal-sky GI escape (`84104564e`, `5f51748d5`, `7df904eb9`). Helper invocations trace no shadow, GI or reflection rays (#7261), the sky-lobe occlusion ray included (`4adcb79b4`).
- **Terrain displacement (TSD-4)** — the spike's verdict was go (#7150); stage 4.1 builds the patch pool, compute and raster (#7152); stage 4.2 puts patches in the TLAS with one refit BLAS per patch mesh (#7221, `ff339f658`) and measures where the premium goes; stage 4.3 picks the lattice level by projected triangle area (`7c1fccdc7`).
- **Legacy mod compatibility, Phase 1 (#6670)** — one plugin identity (`285633f27`), the profile activated at boot (`d497bc3e2`), fold provenance and the conflict report with `--plugin-report` and `lmc-activation.sh`, merges of levelled lists, form lists, outfits, containers, actors, races, items and keyword lists under `--merge-policy`, paired archives, mod roots (`affaa0b8d`), and saves that record their profile (`d3b208048`).
- **AI packages** — Must Complete's hold (#7224) and `EvaluatePackage`'s release (#7243, #7291); tree packages walk their tree again (#7233); Near Editor Location anchors Travel, Wander, Guard, Ambush and Sandbox (#7225, #7254, #7262); Once Per Day survives a load (#7252); `SetPackDuration` declines (#7292).
- **Scripting and menus** — `Message.Show` waits and resumes correctly (#7289, #7290, #7297, #7299); `MenuMode` blocks run on non-pausing menu frames (#7293); Fallout 4's `ShowRaceMenu` declines a non-player target (#7288).
- **Audits and hardening** — the ESM audit (#7096–#7122), parser and Bink / BA2 / CDB hardening (#7123–#7177), the tooling audit (#7178–#7192) and the ECS audit (#7314–#7321); cache keys fold case as the archives do (#7166–#7169, #7180); a load resets the session state it promises to (#7228–#7230, #7253); geometry admission counts live geometry (#6106); the precombine cache keeps one copy of each object's geometry (#6116).
- **PRD sweep** — portable save references to ACTIVE (#7258); radiance-cache GI rev 17 and 18; door runtime rev 8 and 9 (Q2 re-decided: a door with no clips snaps to a labelled open pose); AI packages rev 16; game UI rev 10.

Net (counted at `8700f6166`): tests 12 875 → 13 125 (+250), 0 failing. Rust source lines 976 185 → 993 340, total lines 1 037 747 → 1 055 092, `.rs` files 1890 → 1907. No bench was run; the bench-of-record is now 1794 commits old.

---

## Session 116 — "Sliding Doors": the Oblivion player learns to cast, shoot, block and fall, sleep and level-up get their menus, doors open, lock and sound, and the radiance-cache GI PRD clears Phase 0  (2026-11-18 → 2026-11-20, `f8e0bac1a..aca40315e`, 109 commits)

Session 115 left Oblivion's skill-use leveling live but fed by only 8 of 21 skills: magic, Block, Marksman and falls waited on player actions the engine did not have (#7053 to #7056). This window built those actions as two PRDs (player spellcasting, player archery) plus the combat rows around them, gave the level-up its own menus, and opened a new door-runtime PRD from census to a live gate. In parallel the M-LIGHT radiance-cache GI PRD went from first draft to a closed Phase 0. No milestone closed.

- **Player spellcasting (PRD ACTIVE, #7077)** — Phase 0 decoded the cast rules (#7078); Phase 1 readies a spell and gates, costs and casts Self, saved at `FORMAT_MAJOR` 140 (#7079); Phase 2 lands Touch and Target (#7080); Phase 3 feeds the six schools (#7081). Manual Spell Cost is floored and the rules' provenance relabelled (`2d9bfe7e9`). Touch now follows the authored `iActivatePickLength` ray, settled by original-game trials that also recorded cast timing, area awards and casting noise (#7082).
- **Player archery (PRD APPROVED, #7055 closed)** — the bow's rules row and the arrow's speed and flags (`c44ed44f3`), the equipped arrow, draw and release, saved at v141 (`e15645976`), Oblivion's and Skyrim's arrow damage (`69b74965e`), and Marksman fed by the player's own hit, with live archery gates on both games (`0d6064cd9`, `c4594ed59`).
- **Combat rows** — a blocking defender stops a share of the hit and feeds Block (#7054); a damaging fall hurts the player and feeds Acrobatics (#7056); Oblivion's armor rating and Resist Normal Weapons sit on the shared hit path (`fba412ebb`, gate `oblivion-ghost.sh`). Oblivion now feeds 16 of 21 skills.
- **Oblivion sleep and level-up menus** — PRD (`c078ca688`) and the playable sleep/wait and level-up documents with native fallbacks (#7048, #7086, `250a5ba67`); the menu coverage is pinned at 7 of 54 (#7095).
- **Door runtime (M66, PRD ACTIVE, #7057)** — PRD from the AI packages' Q8 to ACTIVE; the in-cell door motion census (#7058); door state and authored-sequence motion (`50abfd008`); open and close sounds (`e5977a9c7`); a lock held against an activator without the key, script-blocked doors, `door.state` and the live `door-runtime.sh` on Oblivion and FNV (`180080de7`, `0be04d94d`). The swing and the unsourced behaviours stay in #7062. A lock-order cycle the command introduced was fixed the same day (#7093).
- **AI packages** — every walking mover takes the Oblivion pathgrid once blocked, NPCs climb ramps and are not set down on roofs, and Oblivion and Skyrim sitters hold their enter clip on the furniture floor with live seat gates (#6662).
- **M-LIGHT radiance-cache GI (PRD ACTIVE)** — Phase 0 measured V1 to V6 on a live engine and found a fourth cause of missing GI: the adaptive ray budget never left tier 0 on a heavy scene (#7070, fixed in #7076). The scaffolding for Phase 1 landed: debug views, `gi.cache`, telemetry counters, timer brackets, the memory-budget row, and the RCG-COV and RCG-FLAT gates with their pre-cache baselines (#7072, #7073, #7074). The volumetric-lighting and reference-lighting PRDs took review rounds and owner decisions.
- **Fixes and audits** — the `reset_health` lock-order cycle (#7063), smoke-contract coverage (#7064), the `about_to_wait` size pin (#7065), stale docs (#7066, #7067, #7094), a Bink key-frame panic (#7068), the exterior fog height reference (`ac558feb7`), CI's door lock order and lints (`4288659fa`); the distant-LOD, sneak-and-detection and Oblivion actor-value PRDs marked SHIPPED; the audit skills re-synced (`ee9b2c400`).

Net: tests 12 731 → 12 875 (+144), 0 failing (was 2). Rust source lines 966 778 → 976 185, `.rs` files 1866 → 1890. No bench was run; the bench-of-record is now 1508 commits old.

---

## Session 115 — "Sleep on It": Oblivion's skill-use leveling goes from PRD to a level-up in a day, the new-game routes reach Oblivion and Fallout 3, and Oblivion actors walk their own pathgrids  (2026-11-17 → 2026-11-18, `449ea0fed..f3677b704`, 39 commits)

Session 114's closeout left CI red, two Oblivion PRDs half-built and the new-game route working only on New Vegas. This window cleared the CI, then ran the Oblivion skill-use leveling PRD from first draft to a live level-up, carried the start sequence to Oblivion and Fallout 3, and gave Oblivion actors a walk graph. No milestone closed.

- **CI and the Session 114 tail** — the smoke contract loop and the vendored Ruffle machete false positive (`2bfa71524`); two lock-order cycles fixed by acquisition order (`10f7c16fc`); `v0.113` and `v0.114` tagged; the SpeedTree audit clean (`7e239a473`); #6996 closed with Starfield split to #7046.
- **Oblivion skill-use leveling (PRD ACTIVE)** — Phase 0 decode and census (#7049); experience, cost, banking, class and rank-up (#7050); weapon-hit, armor-hit, Sneak, Athletics and Acrobatics emitters, with 8 of 21 skills and 9 of 26 UESP actions fed (#7051); levels, pending levels, attribute picks and the completed-sleep trigger, saved at `FORMAT_MAJOR` 138 (#7052). The stored Health layer for level-up gains landed at v136 (#7044). The live `oblivion-level-up.sh` gate takes a level. Magic, Block, Marksman and Acrobatics falls wait on #7053 to #7056.
- **Oblivion actor values, tail** — creature pools wrap at 16 bits and the auto-calc timing is decoded with an observation protocol and test plugin (`d1e7b0f81`, `b12d04ea1`); the HUD hides the bar of a pool the player does not carry in both drivers (#7043); ingestibles reach the catalog (#7045).
- **New-game routes** — Oblivion's Charactergen quest starts and the player's `MoveTo` ends the script (`8abbd3679`); Fallout 3's CG00 birth quest starts from the default INI (`b972009d7`); both name their new-game cell (`8a67fba80`); both queue their start movie after the start sequence (`5a147d4dc`); the Bink verify items are settled from the executables (#6896 to #6898).
- **AI and the world** — Oblivion `PGRD` pathgrids are read, and Travel routes over them once blocked (`0580afe57`, with `e1ab78673` and `f09ba4ee6`); trigger zones get a `TriggerVolume` from their Havok phantom (`00c2bf882`); a package whose readable condition fails is no longer selected beside an unreadable one (`300a7dbca`); an active effect keeps its own conditions when a spell lists one MGEF twice (#6941).
- **Stealth** — Starfield's detection row is decoded from `Starfield.exe`'s per-setting initializers; formula coverage is 6 / 6 rows (#7046).
- **Renderer** — a far-sun shadow compute pass, the shadow filter radius and the paired-seed A3 content comparison (`ea979a6f7`); `GpuUploadCtx` and the composite pipeline initialization streamlined (`4d820686d`).
- **Closeout** — `audit-ui` cited a renamed pin; `PathGridTile` classified not-saved-by-design (`45ad4ab69`).

Net: tests 12 658 → 12 731 (+73), Rust source lines 962 338 → 966 778, `.rs` files 1861 → 1866. No bench was run; the bench-of-record is now 1398 commits old.

---

## Session 114 — "The Menu": the game UI milestone (M48) reaches the games' own surfaces from the registry up to the race menu, Oblivion's actor values go live, and a save audit drains the day it is filed  (2026-11-15 → 2026-11-17, `e11de827c..b35f2881e`, 93 commits)

Session 113 ended with M65 done and the audit queue full. This window turned to the two PRDs that were ACTIVE and unfinished: Game UI Integration (M48), whose phases had been design-only, and Oblivion Actor Values, whose engine-supplied records had no population or consumers yet. Alongside them, the physics, renderer and save audits filed on 11-15 to 11-17 were fixed in the same week, and a refactor pass cleared the clippy backlog. No milestone closed; M48 stays open at Phase 6.

- **M48 game UI** — Phase 1: one menu registry answers menu mode, pause and input (#6653). Phase 2: a path service feeds the vanilla Skyrim and Fallout 4 HUD meters, and the Fallout 4 compass is driven from the heading (#6661, #7036). Phase 3 (#6665): Scaleform fonts and `$`-key text, script-opened menus through the registry's names, host-method behaviour classes with `ui.host`, and MenuXml pointer and keyboard input. Phase 4 (#6666): Skyrim and New Vegas conversations and script message boxes on the games' own documents, native page labels from the game's settings (#6825), and the native pages leave the overlay crate for `byroredux-native-ui` (GUI-PAGE-006). Phase 5 (#6667): `ShowRaceMenu` opens the race menu. Phase 6 (#6668): Fallout 4 menu open / close script events. `Message.Show()` became latent, so a script waits for the box's answer (`b35f2881e`).
- **Oblivion actor values** — the executable's auto-calc rules settled (#7008), engine-supplied actor-value records and resolution through conditions and the ObScript console (#7009), the population census with the ruleset and regen test (#7010), the consumers pass and a disposition model pinned to UESP's worked examples (#7011). The player's Magicka, Fatigue and Health follow the executable's formula (#7037, #7041); `GetBaseActorValue` stays declined and is recorded as such (#7038); Oblivion ingestibles reach the inventory catalog (#7045, in progress); and a live-load smoke runs across two Oblivion plugin sets (#7039).
- **Save audit, 2026-11-17** — filed and fixed in one day: a live load re-keys the player's `ActorVitals` (SAVE-1, #7021) and rebuilds the load-order-resolved resources (SAVE-2); a save that cannot load back is refused and the loader falls back past one (SAVE-3); the LOW findings (SAVE-4..9) and the five format-discipline findings (D2-01..05) closed with their outcomes recorded.
- **Audit waves** — the physics audit of 11-15 (nine issues, #7012–#7020, plus #6543 and #6549) and the renderer audit of 11-16 (eleven LOW findings, #7023–#7034) are fixed or pinned, each with its snapshot.
- **World and gameplay** — cloud simulation seeding and drift; WATAL's river current advected through bounded phases and the wind's water drift converted per layer; the crafting gate boots beside an enabled bench (#7035); DDS alpha presence is recorded when the upload slot is reserved (#7034); Fallout 4's detection row is decoded from `Fallout4.exe` (#6996) and Fallout 3 `PlayMusic` is settled from the executable (#6946).
- **Housekeeping** — the edition-2024 migration finished and the last clippy warnings cleared; 25 `too_many_arguments` allows became parameter structs and 14 stale ones were dropped (`81e8e7f23`).
- **Closeout fixes** — two tests were red at HEAD and are fixed here: `docs/engine/debug-cli.md` now counts 182 commands (`quest.reset`), and the saved-type shape baseline absorbs `FragmentResumeCondition::MessageAnswered` without a `FORMAT_MAJOR` bump (an appended, name-tagged variant, as `MovieEnded` and `DetectedBy` before it). The audit-skill validator is clean again: `audit-character` had claimed Oblivion has no runtime ruleset, `audit-scripting` named the retired `MenuCodes` resource, and `audit-renderer` cited two pins that the parameter-struct refactor retired.

Net: tests 12 507 → 12 658 (+151), Rust source lines 948 557 → 962 338, `.rs` files 1830 → 1861. No bench was run; the bench-of-record is now 1357 commits old.

---

## Session 113 — "Sneakers": M65 sneak and detection goes from PRD to all six phases in a day, CI goes green and back to red, and seven audits and a tech-debt wave drain  (2026-11-14 → 2026-11-15, `64b7b3818..4fe8bd493`, 194 commits)

Session 112 closed with CI still red and two PRDs (cross-cell travel, Bink playback) finished but not yet marked SHIPPED. This session cleared that backlog first: CI turned green, both PRDs went SHIPPED, and the follow-up issues those windows raised were fixed (#6916–#6934). The Sneak and Detection PRD then went from review to ACTIVE and through all six phases on 2026-11-15. Seven same-day audits and a tech-debt report filled the rest of the window with fixes. The M65 commits turned CI red again on three checks, which this close repairs.

- **CI and toolchain.** rustc is pinned to 1.100.0 and the 1.97–1.100 clippy drift is cleared (`3c9949ec9`). The `-D warnings` gate, red since Session 110, is green (`c576c7a3a`; the plugin's `--all-targets` lane #6985/#6986), and so is the smoke-gate contract loop (`39687cb76`). The ABBA lock-order job was red since the XCT door-fade test; `4c1d54cc0` fixed it by taking `FormIdComponent` before `FormIdPool` in `live_body` / `live_forms`. The scheduler-off lane now runs core's tests (#6992), and the parser real-data lane covers spt, ui, pex and video (#6993).
- **M65 Sneak and detection (PRD `sneak-and-detection`, #6908; APPROVED `191056f4f`, ACTIVE `8d8c02e4b`).** Phase 0 delivered the design, a GMST census over four masters and three executables, and the verify items (#6909). Phase 1 added the stance, `IsSneaking`, `StartSneaking` and per-game stance speed, saved at `FORMAT_MAJOR` 130 (#6910). Phase 2 added the FO3 / FNV detection tick, using the `Fallout3.exe` formula and settings from the load order, and fed its levels to every awareness consumer (#6911). Phase 3 added sneak attacks, Silent Running and Robotics Expert (#6912). Phase 4 put the detection indicator on every game's HUD (#6913). Phase 5 decoded the Oblivion and Skyrim formulas and sneak attacks from the executables (#6914). Phase 6 has FO4 and Starfield use the sight test, as Q2 decided (#6915). Oblivion actors detect since the TES4 `AIDT` decodes (`8473ae994`). That work opened the Oblivion Actor Values PRD, which went from draft to ACTIVE the same day (#7007, phases #7008–#7011). Gates: `m65-stealth-detection.sh`, `m65-robotics-expert.sh`.
- **Shipped PRDs and their tails.** Cross-cell actor travel (`8f187eb44`) and Bink playback (`6ffbbeb3c`) went SHIPPED; for Bink, the owner accepted the risk in the clean-room decoders' provenance (`e53af0bf7`). Follow-ups closed the gaps between the travel, music and save systems: a scripted `MoveTo` on the player is now a cell transition (#6916), each ledgered actor has one identity (#6917), a live load drops the outgoing session's relocations (#6927), and the music locks are taken in one order (#6920). Untrusted movie input is now bounded: header-driven allocations (`030c1747a`, `538992417`), the decoded soundtrack (`706f95884`), a script's `PlayBink` path, which must stay under the data folder (`ba3ee4307`), and a stream that claims more frames than it holds (#6945).
- **Audit sweep 2026-11-15.** Seven audits ran, and most findings were fixed on the same day. The incremental audit (three parts) closed AI-package defects: tree-package leaf conditions, Find-furniture seating, crippled-leg speed, In Cell Dialogue triggers. The save audit found four bugs, all fixed (a live load re-runs created-reference and relocation steps, a quicksave drains queued moves). The ECS concurrency audit found five lock-order cycles and one undeclared read, all fixed in `dfcbcafd5`. The gameplay audit filed two of its five findings and fixed the rest. The scripting audit found that ObScript `%` was not modulus (`b485627e3`). The audio audit found that one unplayable track silenced its whole playlist. The UI audit filed #6994 and #6997–#7006: FNV MenuXml glyph records were read in the wrong field order, a Scaleform container had no length ceiling, and the movie cover let world input through. Gameplay fixes outside the audits: Ready Weapon holsters the weapon (#6942), the line an actor is saying survives a save (#6944), the cloud deck's drift is integrated on the host (#6939), Starfield's 64-bit `BO64` biped mask works end to end (#6778), and localized fields read from their own strings file (#6798).
- **Tech-debt wave (#6947–#6993).** Large functions became phase drivers: NPC assembly, upload flush, the FO4 adapter builder, the volumetrics and composite constructors (#6948–#6952), and `misc/world.rs`, which became a directory (#6947). Duplicates were folded into one home each: the Havok packfile container decoder that hkx and nif now share (#6954), one `LodLoadGate` (#6955), the sfmaterial chunk opener (#6957), the Bink reader spawner (#6959), host readback invalidation (#6960), Papyrus compatibility declarations (#6961), and `Inventory::first_row_of` (#6965). The wave also deleted 21 unreferenced pub items (#6988), fixed doc rot across the engine docs and audit skills (#6966–#6979), turned the renderer's last replaceable source scans into type checks (#6687), and moved more compute passes, composite and ground cover onto the shared teardown helper (#6371, partial).
- **Closeout.** 141 issues closed in the window. 44 had no closing-keyword commit; 41 already carried close comments naming their commit, and #6854, #6856 and #6859 (fixed by commits before the window) get one now. All seven orphan candidates are references to open work by design: #3816, #6371 and #6686 (partial), #6533, and the M65 follow-ups #6935, #6937 and #6995. The audit-skill path check is clean; its five closed-as-open advisories are false positives, each citing a closed fix inside a sentence about a different, open issue. HEAD was red on three CI jobs, all from the M65 commits: `stealth_gmst_census` broke the plugin example ceiling (now re-measured to 75 / 10 209), `Sneaking` had no debug registration (added, along with the `debug-cli.md` row), and the two M65 gates were missing from the SKIP contract loop (added). The ABBA job's failure was the same two test failures. The bench-of-record (`d9a201c71`) is 1262 commits old and was not re-run.

Net: tests 12 417 → 12 507 passing (+90; 0 failing after the closeout fixes, 446 ignored), Rust LOC non-test 940 391 → 948 557 (+8 166), total 1 000 218 → 1 008 626 (+8 408), files 1804 → 1830 (1695 → 1721 outside `tests/`), workspace members 38 (unchanged), issue directories 6743 → 6827. No bench-of-record was run.

---

## Session 112 — "Amadeus": Oblivion, Fallout 3 and New Vegas play their own music through one game-neutral controller, and cross-cell actor travel and Bink playback finish every phase  (2026-11-13 → 2026-11-14, `72010bd15..18d7dd331`, 28 commits)

Session 111 ended with two PRDs mid-phase and an engine that played no background music in any game. This short session finished every phase of both PRDs. It also took the Game Music PRD from ACTIVE (`d67b60595`) to SHIPPED (`110edf7bd`) in about a day. A batch of verify issues (#6899–#6904) then checked the controller against the executables and the GECK and corrected it wherever it had guessed wrong. CI stayed red, and the session added one more clippy error.

- **Game music (PRD `game-music`, #6860, SHIPPED 2026-11-14).** Phase 0 checked in the music census, published it in ROADMAP (#6865) and wrote `docs/engine/music.md` (#6869). The decode side followed: DOBJ music slots, WRLD `SNAM` and ALOC (#6870, `782e23d0a`). `byroredux/src/music` (`45b3b0a64`) is a game-neutral controller with one directive per layer (Hold, Sting, Script, Battle, Location), fed by a per-game translate step. It replaces both the REGN region-music dispatch and the `PlayMusic` path, and the audio crate's two fixed music slots become music voices that only the controller drives. It covers shuffled playlists, crossfades, battle music with recovery, death and level-up stings, folder forms, New Vegas audio-marker media sets as day/night stems by depth, Oblivion's `StreamMusic`, the movie Hold layer, and a music-volume setting seeded from each game's INI. No music state is saved. Gates: `music-fo3.sh`, `music-fnv.sh`, `music-oblivion.sh`. OBSE `GetCellMusicType` / `SetCellMusicType` run on the controller (#6889).
- **Music checked against the executables (#6899–#6904, #6906).** `PlayMusic` replaces the cell's music instead of mixing over it (#6899). FO3/FNV location music reads no region (`Fallout3.exe` `0x745460`, #6900). Oblivion follows `Oblivion.exe`'s precedence, its 1.7 s split fade, no battle recovery, and `StreamMusic` across a cell change (#6903). The stings are the ones the executables play, and the music does not resume after one (#6901). New Vegas gets marker triggers, Dungeon battle music, and `PlayMusic` beside marker music (#6902). Faction-relation media sets play by the conditional faction's relation, so Goodsprings and eight more areas now have music (#6904). ALOC `NAM1` (Faction Not Found), looping and the controller's tension are decoded (`18d7dd331`). The items with no source yet stay open in #6906: marker overlap, battle-source order, set advance, and Retrigger Delay.
- **Cross-cell actor travel (PRD `cross-cell-actor-travel`, #6850, every phase closed).** Phases 1–3 (`4b71155ca`, `7af55a0df`): hop-by-hop routing over a shared `SpaceGraph`, door fades, offscreen journeys saved in `ActorRelocations`, scripted cross-space moves and logical identities (#6852, #6853). `xct-census.sh` publishes arrival rates for five games in ROADMAP's M42 row: FNV 91.4%, FO3 92.6%, Oblivion 96.5%, Skyrim SE 53.1%, FO4 24.6% (#6854, `52e514b62`). This work caused a regression, caught the same day: once identities resolved, a Primm trooper 12 cells away won its Dialogue package and greeted the player from afar. A stuck greeter now greets from where it stands only inside the loaded grid (`34268f498`). Verify items and follow-ups are #6891–#6895.
- **Bink video playback (PRD `bink-video-playback`, #6855, every phase closed).** Papyrus `Game.PlayBink` freezes its caller until the movie ends. The mute and pause-music flags hold the world's sounds and the music. The soundtrack plays on its own slot and the picture follows its clock (`6aa314bcf`). Console `PlayBink` flags now reach the player in the right argument slots (#6858, `d0247fac2`, `bik-flags.sh`). The start sequences of Oblivion, Skyrim and FO4 play to their last frame under `bik-start-sequence.sh` (#6859, `8cf1a7a22`). Phase 1 needed no new code (#6857). Verify items are #6896–#6898.
- **Scripting.** ObScript's `~` is unary minus. Before the fix `set x to -1` stored 0, so Oblivion's VampireScript opened a dream MessageBox in every game, and that box blocked the music gate's death leg (#6905, `ce438eb1a`). 358 records across the three masters negate an operand this way.
- **Closeout.** 48 issues closed in the window. The 31 with no closing-keyword commit (phase trackers, and the music sub-issues behind `45b3b0a64`'s multi-issue `Fixes` line) each carry a close comment naming their commit. The three orphan candidates (#3301, #3816, #6906) are open on purpose. The audit-skill gate failed on 13 music symbols that `45b3b0a64` removed, so this close rewrites `audit-audio`'s music dimension around the controller, updates `audit-skyrim`'s REGN-music note, and gives `byroredux/src/music` an owner row. CI is still red. Clippy fails on Session 110's three `byroredux-plugin` errors, the renderer build script's `manual_is_multiple_of`, and a new `map_entry` in `esm/cell/spaces.rs` from `7af55a0df`. The smoke-contract loop still fails on `BYROREDUX_SKYRIM_DATA`. The bench-of-record (`d9a201c71`) is 1067 commits old and was not re-run.

Net: tests 12 349 → 12 408 passing (+59; 0 failing, 432 ignored), Rust LOC non-test 934 790 → 940 391 (+5 601), total 994 549 → 1 000 218 (+5 669), files 1794 → 1804 (1685 → 1695 outside `tests/`), workspace members 38 (unchanged), issue directories 6724 → 6743. No bench-of-record was run.

---

## Session 111 — "Cinema Paradiso": the games' movies play in process (Bink 1 through `mercs2_bink`, clean-room Bink 2 video and Bink Audio), FNV gains a new-game route through chargen and a gated VCG02 route out of the saloon, cross-cell actor travel goes ACTIVE, and M35 closes  (2026-11-08 → 2026-11-13, `7d53e68fc..3ebecb7ec`, 103 commits)

Session 110 closed with distant LOD, volumetric lighting, perks, AI packages and VATS mid-phase and CI red. This session finished M35. It then moved most of its effort from rendering to play: a New Vegas character can now be made at Doc Mitchell's and followed out of the Prospector Saloon. Two new PRDs went ACTIVE on 2026-11-11 (cross-cell actor travel and Bink video playback). The Bink one grew from a system-FFmpeg bridge into two clean-room decoders in three days. CI stayed red. Clippy's Session 110 errors were never fixed, and the session added three test reds (fixed in this closeout).

- **Bink video (PRD `bink-video-playback`, #6855).** `PlayBink` used to log "no Bink decoder". It first played Bink 1 full screen through the system FFmpeg (`6e64c453b`: four request flags, game time held like the loading cover, `video.skip` / `video.status`). Two days later Bink 1 decoded in process through the pinned pure-Rust `mercs2_bink`, so players install nothing (`e13628ab4`; on all 47 Bink 1 files of Oblivion through FO4 every frame is bit-identical to FFmpeg's). Q2 was then re-decided (`70ccdb188`): Bink 2 also decodes in process. `byroredux-bink2` is a clean-room KB2g/KB2j decoder written from MultimediaWiki and black-box probes of the DLL. Its planes are identical to `bink2w64.dll`'s on all 74 680 frames of the 54 FO4/FO76/Starfield files, and AVX2 slices decode 4K in about 4 ms a frame on four threads (`8e11d49a4`, wired in `c678f1065`). `byroredux-binkaudio` gives those movies sound (`3ebecb7ec`). Each crate keeps a `CLEANROOM.md`.
- **New Vegas, start to Goodsprings.** The new-game flow runs the intro quest and chargen (name, sex and race land on the new saved `CharacterIdentity`), and leveled item lists fill `AddItem` (`50e62096b`). ObScript `Say` runs a spoken line's Begin/End result scripts, and quest scripts run in menu mode (`e8fdab51a`). Force-greets honour their trigger location and NPCs follow up (`0d1c81b7b`). VCG02 now runs out of the saloon. FO3/FNV NPCs offer every running quest's topics and open on GREETING (`40900c374`). A Say-Once line is spent when it starts (`71d1e9ebb`). A Travel to the current location stays put (`61a1da1cd`). Scripted `EquipItem` wields a weapon (`da95c875d`), and drawing a gun marks it drawn (`5fbfdc3f7`). Gates: VCG02's route (`759ecc50c`), Sunny's follow-up greeting (`57efb7025`), the dt1 dialogue gate under Xvfb (`90758ab58`) and the shooting tutorial on the live enable edge (#5065, `d155c101e`).
- **Cross-cell actor travel (PRD `cross-cell-actor-travel`, #6851–#6853).** The `inspect cross-space-census` probe, a relocation ledger for actors that leave their home cell, and a `door_hop` arrival through one load door, built for VCG02's Sunny (`1d4251590`). A handover now drops the load door a Travel chose (`d6925b1e9`). A sneak-and-detection PRD is drafted (PROPOSED, `edb3bf3fd`).
- **Distant LOD (M35) closed.** Phase 4 (#6640): Oblivion's terrain-LOD albedo gain is measured and stays 1.0, and Skyrim's 0.36 holds on two more scenes. The MegatonWorld terrain-seams gate exempts the worldspace's own authored LAND seams, so the FO3 boundary profile passes (#6500). The parent #6633 closed on 2026-11-10 with every phase done. The owner-reserved visual check of reversed-Z boundary frames was done after the close and showed no difference.
- **Volumetric lighting, M-LIGHT, NIFAL.** The interior sun-path census classifies every interior by the volumes the converter chain would build. A9 measures interior day/night on a fixed camera against a repeat-noise floor, and the VLM-INT-004 door route takes eight of nine census cells through a door (#6727). Volumetrics audit fixes: the beyond-grid height-fog integral no longer overflows and has a numeric host oracle (#6828, #6829), along with #6827, #6830–#6834, #6836 and #6837. M-LIGHT #6721 has its flat-floor control, A11 and A13 measured (PRD rev 31), and waits on the owner. NIFAL audit (#6816–#6822) and FO4 BGSM follow-ups (#6845–#6849). A synthetic-parallax prototype integrates tiling normal maps into height for static meshes with no authored height. It sits behind `render.static_parallax_depth_m`, default 0 (`51ce1c2f9`, censuses `997dc05cd`).
- **Sky.** WTHR DATA byte 10 is inverted, so clear weathers were read as storms and Oblivion's clear skies strobed lightning. It is now decoded the right way, and lightning needs an authored Thunder sound (`d47fe1bbd`). The volumetric cloud deck drifts at the capped layer speed (`ea1f464b9`).
- **Gameplay phases.** VATS limbs (#6646): crippled legs slow actors and a crippled arm weakens a melee swing, VATS hits strike a part at its damage multiplier, and a saved `DismemberRecord` answers `IsLimbGone` / `GetKillingBlowLimb` (`vats.limbs`). Perks (#6657): the FO4 dialect, the player's activate entries, and `GetSleeping` / `GetUnconscious` / `GetIsCreatureType`. AI packages: UseWeapon's PLD2 and flag set and the melee class (#6656, decision Q1); Skyrim+ procedure trees installed leaf by leaf (#6660); Oblivion Find object types (#6662); data-gated archetype idles (#6663); and one schedule origin for Skyrim/FO4/Starfield weekdays (#6658, closed). Eight FO4 creature rigs are posed from XRGD (#6065). M48 Phase 0 closed (#6643).
- **Tooling and test hygiene.** The source-scan triage continued: six more text scans became behavioural or type-level checks, and two more classification passes ran (#6686, #6687). The bench applies its pinned pose as yaw/pitch, so FNV no longer renders rolled 180° (#6775). The Skyrim and FO4 water and cycle smoke profiles clear `image_health` under fsr3 (#6842, #6843). Background audit agents name their model (`63148f10a`).
- **Closeout.** 75 issues closed in the window. The 53 without a closing-keyword commit in range were all fixed by keyword commits before `7d53e68fc` and closed when those were pushed (all of them were already recorded in Session 110), so none needed a comment. The 12 orphan candidates are open trackers or phases (#6855, #6851–#6853, #6656, #6721, #6686/#6687, #6816/#6818, #6065, #6486). This close fixes three test reds: two components with no debug registration (`CharacterIdentity`, `DismemberRecord`), the `nif` / `terrain-height` example-target ceilings (re-measured for the synthetic-height censuses) and ROADMAP's line cap. It also adds the missing audit owner rows for `bink2`, `binkaudio` and `video`. CI is still red on clippy (the three Session 110 `byroredux-plugin` errors plus a new `manual_is_multiple_of` in the renderer build script) and on the smoke-contract loop's `BYROREDUX_SKYRIM_DATA`. The bench-of-record (`d9a201c71`) is 1037 commits old and the M-LIGHT baseline (`688f42705`) 537; neither was re-run.

Net: tests 12 182 → 12 349 passing (+167; 0 failing after the closeout fixes, 428 ignored), Rust LOC non-test 915 649 → 934 790 (+19 141), total 974 738 → 994 549 (+19 811), files 1751 → 1794 (1646 → 1685 outside `tests/`), workspace members 35 → 38 (`video`, `bink2`, `binkaudio`), issue directories 6694 → 6724. No bench-of-record was run.

---

## Session 110 — "The Mist": region weather and the haze floor open the volumetric-lighting PRD, distant trees reach Oblivion and Fallout 3, perks, AI packages and VATS get phase-gated runtime, four audit fix waves drain, and CI is still red  (2026-11-06 → 2026-11-08, `1b043a533..9e88a183b`, 201 commits)

Session 109 closed with the refactor wave done and CI red since 2026-11-04. This session first cleared the three red-CI causes it had named, then spent most of its time on PRD-gated phases that ran side by side: volumetric lighting (M55), distant LOD (M35), perk entry points (M24.2), AI packages (M42) and VATS. Four audit bundles (ESM, CHARAL, renderer docs, concurrency) were filed and fixed within the window. CI went red again by the close, for two new reasons.

- **CI repairs.** The clippy lints at `03f9d2158`, the NIF corpus guard (`bto_segment_census` now filters through `corpus::is_nif_entry`) and the river-current lock-order test (it takes `WaterPlane` before `WaterBedField`) were fixed. By the close, `main` fails again: `cargo clippy` reports three errors in `byroredux-plugin` (`large_enum_variant` twice in `misc/magic.rs`, `is_multiple_of` in `sub_reader.rs`), and the playable smoke-gate contract loop does not neutralise `BYROREDUX_SKYRIM_DATA`.
- **Volumetric lighting (M55, #6729).** The PRD went ACTIVE after the owner's decisions, Q7 deciding an exterior haze floor. Phase 0 (#6724) ran the region-weather, god-ray, height-fog and placed-beam censuses and settled the authored fog power's curve form from shipped shader bytecode (VLM-HF-001); its A6 grid-reach baseline fails at HEAD. Phase 1 (#6725) resolves weather per cell at the EXAL boundary from `REGN` tables (`ea5417dc7`; live on FNV, Goodsprings → `NVWastelandGS` by region merge, Black Mountain → `NVBlackMountainWeather` by region override), feeds the fog power into the ramp fit, decodes the FO4/FO76 height-fog tail and the Skyrim `VOLI` / FO4 `GDRY` records, and takes a Show-Sky interior's weather from the region its `XCCM` names. Phase 2 (#6726) added the haze floor, a shaft lab with a golden-frame gate, shaft-range measurement and an alpha-aware froxel sun trace (`BYRO_SUN_ALPHA=0` A/B); `BYRO_SUN_DUST` stayed an off-by-default experiment and the dust wash is unsolved. Phase 3 (#6727) caps marked sky apertures at the nearest, makes interior shaft dust visible, and loads FNV `FXLightBeam` placements so the beam converters run live; the interior A10 gate went red and was repaired (#6730). Two Phase 0 leftovers are filed (#6771, #6772).
- **Distant LOD (M35).** The `lod-coverage` gate counts the tree and placement rings and measures the resident-boundary moat (#6637); that run showed Oblivion's placement ring at 0 resident, because its `.lod` files were looked up under `meshes\`, and 50 after the fix. Distant trees now draw on Oblivion (crossed cards from a runtime billboard atlas) and Fallout 3 (the authored `_lod_flat.nif` meshes) (#6638), with bounds-checked readers for the `.dtl` and `treetypes.lst` files whose bytes the headers do not declare (#6678). The moat is closed per cell at level 4 (#6639), the FO3/FNV `.dlodsettings` descriptor is read (#6640, still open), and reversed-Z is the shipped depth mapping (`09940503b`, #6642). Also: TAA resolves jittered silhouettes instead of hard-rejecting them, and FO3/FNV surfaces that author an environment mask reflect, weighted per texel.
- **Perks, AI packages, VATS.**
  - Perks (M24.2): the PERK decode residue closed (#6652). Phase 2 (#6654, `3be5bc52c`) added Quest and Ability bodies that follow the actor's perks, level-up gates with the NNAM chain, `perk.hooks` / `perk.compose` and a hook catalog tied by test to every FO3/FNV (0–73) and Skyrim (0–91) hook. #6657 is open: the dialect owns hook indices, Add Leveled List On Death fills the victim's inventory, and a VATS sequence that kills restores Player Kill AP Reward.
  - AI packages (#6656, open): Find seats on furniture, activates flora and hunts actor classes; UseWeapon waits for its location and fires the actor's own weapon; ambient packages read Once Per Day, Must Complete and Continue If PC Near; `pack.ambient` names why an actor runs its package or declines; procedure 11 declines as unsourced-semantics; Skyrim+ AnimationType 4 resolves to a Lean marker.
  - VATS: Concentrated Fire prices repeat shots (#6422), VATS ends on a cell transition and on the player's death (#6625), and the cover fan reads the sparse collider-owner column (#6484). M48 Phase 0 has its first verify answers and an INFO result-script census (#6643).
- **Audit fix waves.** ESM: the HEDR profile, PERK, MUSC/MUST (now `parse_musc` with the remap, #6788), REGN, lstring and FO76 decoders (#6777–#6807). CHARAL: derived-stat rows read the authored `fAVD*` GMSTs, a Skyrim jail sentence caps at seven days, `FactionReputation` is saved (#6756–#6770). Renderer and ground cover: shader/Rust mirror pins, ledgers, a truncated BC DDS refused instead of panicking, one residency change per handle per flush (#6734–#6754). Concurrency audit of 2026-11-08: eight findings filed and fixed the same day (#6808–#6815), among them a texture promotion panic that aborted the process (#6810) and a linear capture committing its readback before `queue_submit` (#6811). Also: one ESM parse serves interior and exterior sessions (#6591), Skyrim's Use Land Data children inherit Tamriel's landscape (#6594), and compute-pass teardown goes through `descriptors::destroy_pass_objects` for SVGF, TAA, SSAO and caustics (part of #6371). M-LIGHT's A3 residual was attributed to accumulator age (#6603).
- **Closeout.** 153 issues closed in the window. 46 had no closing-keyword commit in range: 35 were fixed by Session 109 commits and closed after the boundary, and the other 11 (#5802, #6143, #6481, #6532, #6637, #6638, #6724, #6725, #6801, #6803, #6806) got close comments naming the landing commit. Two of them were the `Fix #A #B` sibling hazard (#6801, #6806). Seventeen orphan candidates stay open as forward-looking trackers or partial fixes. Two stale symbols in the audit skills (`apply_cell_climate_override`, replaced by `apply_cell_weather`; `parse_musc_remapped`) were corrected. The bench-of-record (`d9a201c71`) is 933 commits old and the M-LIGHT baseline 433; neither was re-run.

Net: tests 11 962 → 12 182 passing (+220; 0 failing, 411 ignored), Rust LOC non-test 902 248 → 915 649 (+13 401), total 960 902 → 974 738 (+13 836), files 1734 → 1751 (1629 → 1646 outside `tests/`), workspace members 35 → 35, issue directories 6612 → 6694. No bench-of-record was run.

---

## Session 109 — "Metropolis": a one-day refactor review is drained into layering, per-subsystem registration and grouped state; M-LIGHT's shadow penumbra is measured against Mitsuba and its sampler corrected; the audit fix waves finish; CI goes red and stays red  (2026-11-04 → 2026-11-06, `fa4c1a9bd..9e14af069`, 142 commits)

Session 108 closed with CI green, M39 on live mip promotion and M-LIGHT entering Phase 3. This session began by finishing the audit fix waves, then spent most of its time on two things. M-LIGHT's Phase 3 measured the shadow penumbra against the Mitsuba reference and found a sampler bias. A refactor review (#6680, filed 2026-11-05) produced about forty issues, nearly all closed within a day. CI went red on the evening of 2026-11-04 and was still red at the close.

- **Audit fix waves (2026-11-04).** CTDA, gameplay and scripting fixes: a mine blast no longer replaces a colliding HitEvent (#6540), FO3/FNV EXPL DATA is read at xEdit's offsets (#6541), a random-conversation partner is no longer orphaned (#6542), and four more FNV getters answer CTDA through the VM (#6545). Crime and jail paths were hardened (#6569, #6573) and CTDA 659 is foreign on FO4 (#6570). A scripted AddPerk raises a held perk's rank (#6619), MenuMode answers Oblivion's barter code 1008 (#6620), and Starfield/FO76 RACE subgraph roles decode by game (#6621). EXPL/PROJ layouts were fixed for FO4 and FO76 (#6562, #6563). The three red HUD smokes and the p6, bleedout and day-night smokes were repaired (#6609, #6611, #6613, #6616). Physics and renderer fixes: #6486–#6488 and #6608. Level-0 NPC_ gear resolves at the LVLN pick's level (#4232). The Access rows of interaction, container-loot and combat-damage declare what M43 made them acquire (#6546).
- **M-LIGHT Phase 3 (#6603).** The entry gates ran: A2–A5 and A14 baselines at tier 3 (rev 18), frozen floors and L1/L2 bias budgets (rev 20, `dd4625e47`), and a gate runner that reads the threshold table (`4f8f52964`). Built: the physical 0.0047 rad exterior sun (RLT-SHD-007, `b2e72e1c4`) and a shadow filter whose reach follows the penumbra (RLT-SHD-003, `a2180dd18`). The A5 plank was diagnosed in two steps: the error is mid-penumbra darkening, and it comes from the normal-mapped floor (rev 23–24). RLT-SHD-012 (cosine-weighted shadow-ray visibility) was proposed (rev 25) and withdrawn after a test showed no effect (rev 26). That test never ran the weighted code, because opaque geometry runs `triangle_early.frag.spv` and only `triangle.frag.spv` had been rebuilt. With both variants built the requirement was reinstated (rev 27) and landed in `55ba81e20` (#6721, rev 28): the plank's signed bias goes from −1.4e-3 to +1e-5 and the unfiltered penumbra rung matches the reference within 4e-4. A11, A13 and a flat-floor control are still owed before #6721 closes.
- **Distant LOD Phase 0 (#6636).** The V3, V4, V6–V9, V11 and V13 censuses ran (`6a4ec5b62`, `f41103b53`, `9b812f948`) and PRD rev 6 answers V1–V14 (`41b74db49`). FO3's distant-tree files carry bytes their headers do not declare (38 of 108 `.dtl`, #6678). Starfield texture-streaming A6–A8 were measured; A11 repeated time-pinned and is still open (`e9e3ac072`).
- **M39 texture streaming.** A texture pool budget with eviction and declines (`9179059a4`); the wanted-mip pass fell from 1.5 to 0.5 ms a frame (`dd2cd84e9`); deferred descriptor writes replay against the live view (`23f4aeee3`); `tex.residency` counts whole-file floor reads (`2fa176db2`). The measured results and open gates are in design §12 (`780e37fc5`). The default flip stays withheld.
- **Ground cover and ESM.** Density-weighted mean grass colour (`da6d65dc1`), a wider blade with more chroma (`4c48e5754`) and local wind gusts (`69a3b0b30`). A loading-stage frame no longer dispatches stale scatter (#6608). Skyrim MUSC/MUST decode and REGN RDMO resolve to a track file (`03f9d2158`, part of #3816).
- **Refactor wave (#6680).**
  - Layering: components, render, systems and asset_provider stop naming the layers above them (#6711–#6717). Z-up to Y-up helpers move to `zup_yup` (#6713).
  - Grouped state: `App` and `VulkanContext` fields move into `BenchState`, `GroundCoverState`, `UiState`, `CaptureState` and `SkinningState` (#6693–#6700).
  - Large functions become phases: `record_skinned_blas_refit`, `build_blas_batched` and `record_geometry_pass` (#6708–#6710).
  - Scheduler: `Access::with` (#6701), named `run_before`/`run_after` constraints (#6702), and Late, Update and PostUpdate systems register from per-subsystem files (#6703, #6704). Saved columns and resources install per subsystem (#6705, #6706), and 22 `flush_*` methods share one drain helper (#6707).
  - Shared steps: both mesh spawn paths attach components through one step (#6690, #6692). Placed armor draws its world model (#6691).
  - Shader contracts: `CameraUBO` and `GpuInstance` each come from one header (#6682, `b8233b4b2`). Each buffer_reference block is declared once (#6681), and the GLSL field parser reads every declaration on a line (#6683).
  - Source scans become real tests: schedule order is read from the built schedule (#6684), and a syntax-tree check replaces string search (#6685). Source scans are classified in passes (#6686, #6687, #6689; the first two stay open), and the Pattern-B marker consumers run (#6688).
  - Policy: function-size pins count code lines (#6720) and the comment rule is stated (#6719). A scheduler profile on three scenes found nothing worth promoting to parallel (#6718).
- **Diagnostics and audits.** GPU diagnostic checkpoints and frame tracking (`0ee0090a2`). The SpeedTree audit found a dead wind early-out and a stale skill citation, both fixed (#6722, #6723).
- **Closeout.** 99 issues closed in the window. Four had no closing-keyword commit: #4747, #6600 and #6605 carry close comments, and #6602 got one at this close (fixed in `083f52b49`). Twelve orphan candidates stay open; #6636's Phase 0 looks finished and needs a decision. CI on `main` has been red since `03f9d2158` (clippy). By `55ba81e20` it also fails the NIF corpus guard (`bto_segment_census.rs:67`, from `6a4ec5b62`) and the lock-order detector (the river-current test). The last green run is `305af7beb`. The bench-of-record (`d9a201c71`) is 731 commits old and the M-LIGHT Phase 1b baseline is 231 commits old; neither was re-run.

Net: tests 11 757 → 11 961 passing (+204; 1 failing, 403 ignored), Rust LOC non-test 891 289 → 902 248 (+10 959), total 948 915 → 960 902 (+11 987), files 1646 → 1734 (1542 → 1629 outside `tests/`), workspace members 35 → 35, issue directories 6561 → 6612. No bench-of-record was run.

---

## Session 108 — "Downsizing": M39 texture streaming goes from an approved PRD to live mip promotion, cutting FO4's texture memory about six times; M-LIGHT's Phase 2 exit gets its evidence and Phase 3's gates run; six wave-1 PRDs go ACTIVE  (2026-11-02 → 2026-11-04, `db4182e86..3dd5c032e`, 64 commits)

Session 107 ended with CI green again and M-LIGHT as the only PRD running. The wave-1 PRDs were drafted but not reviewed. This session gave six of them a second review round and made them ACTIVE with tracking issues. Then it built the first of them, texture streaming (M39), from APPROVED to on-demand mip promotion in two days. M-LIGHT checked in its Phase 2 exit evidence. The first run of the Phase 3 gates stopped on test setup that had never run before, and that setup was fixed. The remaining 10-31 audit findings were fixed on the first day.

- **M39 texture streaming (#6626, 2026-11-03 → 11-04).** The PRD went APPROVED, then ACTIVE (`fab4280c6`, `268f1c8c0`). Phase 0 (#6627) exposed the BA2 DX10 chunk layout and added census tools (`36b55c728`). Its results are in the design doc [`texture-streaming.md`](docs/engine/texture-streaming.md) (`4fe19016f`, PRD rev 6 `21859c13f`). A 12 000-frame validation soak retired the BC2 long-run staging-overrun Known Issue. The soak also showed that the validation-on banner was tripping the smoke error gate (`7cc1fccad`). Phase 1 (#6628) changes four things: DDS uploads can start at any mip level, and a staging overrun is now an error in release builds too (`073e3af53`); `average_rgb` reads a payload that starts at any level (`0b656cdd6`); residency uploads the floor first, promotes later and reports through `tex.residency` (`494d077b2`); and the switch is applied before the first cell loads (`e3c6273f6`). Streaming stays off by default. Phase 2 (#6629, still open) adds:
  - a BA2 read that inflates only the chunks from the wanted mip down (`f70d041de`);
  - floor reads and promotion requests (`2e30cdf10`), with promotions read on a two-thread streamer pool (`3d67d963e`);
  - per-mesh UV texel density (`70f765bb8`), used by a per-frame wanted-mip pass that decides promotions and delayed demotions (`15ee603de`);
  - a `tex-stream:` bench line (`93a0071b6`).

  On FO4 MedTekResearch01, with streaming on, texture images settle at about 124–136 MiB, against about 750–770 MiB with it off. The cell's floor-ready time falls from 3.3–3.9 s to 1.2–1.5 s, with zero validation messages. From `2e30cdf10` until `f81a22451`, the first-upload path dropped every cubemap and array texture with streaming on or off. On MedTek that was 27 `_e` cubemaps.
- **M-LIGHT (#6595).** The Phase 2 exit evidence is checked in (#6602, `083f52b49`, PRD rev 16). A8 passes. The A7 GI deficit is published at every tier and stays report-only until the radiance cache. A11 leaves 0 tiles out of tolerance. A13 is within its ceiling: a 7-run rerun settled the one noisy Whiterun TAA row. V9 asked whether `renderer-stepped` makes a skinned pose depend only on the frame index. It does, so no new bench mode was needed (#6605, `6aa79aa1b`). Phase 3 (#6603): the first run of its entry gates stopped on test setup that had never been run. `renderer-stepped` now accepts an explicit `--bench-camera static` (`33375052f`, rev 17). The caster-free reference scene keeps its textures (`08bb09b2e`). Reference hit positions are in world units (`d98007616`). The Mitsuba export's normal-map settings are corrected (`15550327e`).
- **PRDs.** Six wave-1 PRDs had review round 2 folded in: texture-streaming, distant-lod-completion, perk-entry-points, vats, game-ui-integration and ai-packages-completion (`eb5f6e110`..`eba979dfb`). Those six and legacy-mod-compatibility went APPROVED (`6dc736c6e`, `f0dc7dc70`, `defbbbef7`, `fab4280c6`) and then ACTIVE with tracking issues filed (`268f1c8c0`, `fe1cb1a57`). Each milestone row now links its PRD. A new starfield-memory PRD covers the RAM and VRAM that a Starfield interior load costs. It was drafted and reviewed once, and is PROPOSED (`3918ebe0d`, `0de85e80c`).
- **Audit fixes (2026-11-02 → 11-03).**
  - Renderer: underwater god rays stay anchored to the world and read depth unfiltered (#6495, #6496). The moved-surface overflow warns once per episode and reports on `rt.integrity` (#6493, partial: the cap is still 64). The instance-SSBO order pins compare call order (#6494).
  - Physics: blended surfaces that author no collision get no stand-in collider. Oblivion's cobwebs and FX sheets were 8 949 REFRs of zero-thickness walls (#6555). Skyrim LAND colliders carry their LTEX's MATT Havok material, the BSCRC32 of the MATT name (part of #6048, `4ce5ddf2a`). Corpse-pose parking no longer checks the game (#6490). The contact-rescan gate counts the wind swell too (#6489).
  - FO4 prop behavior graphs now resolve `..`-relative paths and `.hkt` names, so 184 of 187 projects load, up from 0 (#6556).
  - Scripting: nine more FO3/FNV getters (#6558) and four Oblivion getters (#6554) answer CTDA conditions through the VM. The type after `as`/`is` must be on the keyword's line (#5445). Four more subsystems install and save their own state (part of #5802). #6559's premise did not hold: FO3/FNV armed mines are PGRE placements, and the mine weapons are loot, so no change was made (not planned).
  - Hygiene: `clippy --all-targets` is green again (#6492), and the smoke-contract checker runs `m-exteriors.sh --self-test` (#6553). The rest are pins and doc fixes (#6550, #6551, #6552, #6497, #5349).
- **README.** The Bannered Mare, Heinrich Oaken Halls and Prospector Saloon hero shots were refreshed after the lighting overhaul. The New Vegas Strip and the Great Forest replace the Prospector exterior and the Cyrodiil ruins (`ec4592b5b`..`8fb9b21d8`).
- **Closeout.** 33 issues closed in the window, and 14 of them have no closing-keyword commit in the range. Five of those carry a close comment (#5586, #6491, #6559, #6627, #6628). The other nine have `Fix`/`Closes` commits that landed just before the boundary and were closed on push: #6561, #6582, #6589 and #6618 from the Session 107 close, and #6596–#6598, #6601 and #6607 for M-LIGHT. Four orphan candidates stay open on purpose: #5802 and #6048 got only partial slices, #6143 has work left, and #6493's cap is still 64. The audit-skill validator found a stale guard name in `audit-fnv` (#6490 renamed the test) and a `texture_streamer.rs` with no owner row. Both are fixed. CI on `main` has been green since `db4182e86`, the first run after Session 107's fixes. The exception was two red runs on the blocking clippy step during the Phase 2 work (`2e30cdf10`, `defbbbef7`), green again from `fe1cb1a57`. The bench-of-record (`d9a201c71`) is 588 commits old and was not re-run. The M-LIGHT Phase 1b baseline is 88 commits old.

Net: tests 11 719 → 11 757 passing (+38; 386 ignored), Rust LOC non-test 886 562 → 891 289 (+4 727), total 944 131 → 948 915 (+4 784), files 1642 → 1646 (1538 → 1542 outside `tests/`), workspace members 35 → 35, issue directories 6561 → 6561. No bench-of-record was run. The M39 MedTek figures come from the `tex-stream:` bench line (3 interleaved reps per arm, `93a0071b6`).

---

## Session 107 — "Hidden Figures": M43's last leftovers ship, a PRD gate opens and M-LIGHT becomes the first PRD to run, measured against Mitsuba; close-range fire leaves the froxels; FO3/FNV/FO4 placements replace a model's root  (2026-10-30 → 2026-11-02, `7cca30574..7f2d98944`, 118 commits)

Session 106 closed M43 with a list of producers that waited on gameplay the engine lacked. This session built that gameplay first. Then the work turned to rendering quality. From 2026-11-01, feature-sized work needs an approved PRD, and reference-lighting became the first PRD to be approved and run: every lighting term is measured against a converged external reference instead of judged by eye. The fire, smoke and explosions pass ran alongside it, the 10-31 comprehensive audit suite ran, and a placement fix lined up kit interiors on three games.

- **M43's leftovers (2026-10-30 → 10-31).** New producers: `DEAD` (actors discover bodies, `b2049af06`), the natural `AHEL` (moving actors greet each other, `da9e669c1`), `NVPE` (`TeachWord`/`UnlockWord`, `f90c57978`) and `ARRT`/`ESJA` (`SendPlayerToJail` and the escape check, `36d7bfbd6`). FO4's six events also got producers: `LOCK`/`IRON` through player lockpicking and aiming (`9e17ebce1`), `OAAT` with payloads read from the game's `Quest.pex` (`4e6132a73`), `TMEE` from placed proximity mines (`c36ab4125`), and `HACK` on locked terminals, with `AOBJ` identified as the attraction-rule system (`ccccbaf03`). Node-level `HNAM` reset windows and the complex-scene flag landed (`0957d6b69`, `005aa8a08`). `FNAM` bit 2 is built as an inferred per-link shares-event (`af51f6730`). Crafting gained Smithing XP (`96d050795`), improving at the grindstone and armor workbench with the Smithing perks (`2c55546f4`, `b54bc65a8`), and Skyrim armor rating with physical damage reduction (`31aca901d`). The dialogue page shows a speaking cue, subtitle emphasis, numbered replies and said-markers (`c2742a901`). Each piece has a live `m43-*.sh` gate (`4dd6197dc`..`834e83822`). The tempering gate found that the `ItemInstancePool` was never created at boot (`542f3de7b`).
- **The PRD gate (2026-11-01).** `docs/prd/README.md`, a template, `scripts/check-prd-conformance.py` (run in CI) and the `/prd` skill (`66550cf8a`). 27 milestone PRDs were drafted and left PROPOSED (`2c3a9ce9f`), and the legacy-mod-compatibility PRD moved under `docs/prd/`.
- **M-LIGHT, the first PRD to run (2026-11-02, #6595).** reference-lighting went APPROVED, then ACTIVE (rev 8 → 14), with every open decision taken. Two M51 tools were built for it: a scene-linear OpenEXR capture (#6597, `75b4024df`) and a deterministic Cornell → Mitsuba 3 exporter (#6600, Phase 1a scope, `f02dfaacb`). Phase 1a added the measuring apparatus: a Lambertian reference material (`f3da18aac`), an SVGF bypass with `traced_share` / `filtered_direct` views (`9643dd060`) and a gate runner (`121d6e65a`). Its point-calibration rung found shadow rays hitting their own floor near a coordinate plane; ray-origin offsets now floor at the largest component's error scale (#6607, `49324fc95`). Phase 1b recorded settled tiers and pinned-tier cost per scene (`688f42705`, ROADMAP §Lighting fidelity). Phase 2 (#6602) made SSAO darken only the untraced share and shaded path hits in the primary surface's Lambert convention; the π gap between the two was about 68% of the GI deficit (`6f43c9bd4`). Widening the RT-LOD GI gate cost 3–11 ms on game scenes, so the owner deferred it to the radiance cache (`a89ca367e`). Phase 3 (#6603) has penumbra, contact, temporal and reservoir-clamp gates, plus a normal-mapped validation plane; they report only until the owner sets budgets (`316be73db`, `744ee29a8`, `282be9c20`).
- **Fire, smoke and explosions (#6531, 10-31 → 11-01).** Phase 1 (#6533): nearby fire is simulated on a world-space local grid and drawn by a depth-aware march in composite, no longer in the froxels (`1adf9bdc1`, `626197ae5`, `d3e3acc7b`). Overlapping boxes no longer nest, box faces cross-fade and the march skips empty space (`a1a243bc2`). Phase 2 (#6534): a `dense_march` reference and an adaptive step make composite 15–32% cheaper at under 0.2/255 mean error (`1d1ebf836`). Phase 3 (#6535): steam is now its own species with a Draine phase function (`eda7d1535`, `46438e1c6`, `af5d065fd`), and a baked phase table plus a sun-specialised pipeline won back the cost (`2f3e16891`, `15a4ecf10`). All three phases are waiting for the owner's visual review. The owed fire-lighting A/B ran on Skyrim: no blow-out, but the derived reach sits at its 64 m clamp (`8985a2e99`).
- **A placement replaces a model's root (2026-11-02).** FNV Prospector's kit pieces carry a 90° root rotation, and their walls line up only when the REFR placement replaces it instead of composing with it. FO3 (Museum of Technology) and FO4 (Arcjet doors) were checked the same way, and the owner confirmed both in engine. Oblivion, Skyrim, FO76 and Starfield still compose (`62782dd3b`, `7f2d98944`).
- **Audit waves.** The rest of the 10-26/10-28 findings were fixed: FNV Damage Threshold applies once per VATS shot (#6440), an uncarried weapon skill prices at 50 (#6441), non-positional sounds skip kira's ear model (#6437), folder-form `MUSC` is gated (#6438), CHARAL's TES pool ids become optional (#6430), and the sourcing notes are corrected (#6431, #6436, #6442). Tech-debt fixes: `mesh.rs` split (#6520), `SceneBuffers` teardown (#6521), one shared root walk for the hygiene scans (#6522), stale split-file line references (#6523). The 10-31 comprehensive suite ran 30 of 30 audits: no CRITICAL findings and three HIGH. #6561 (crafting's `improve_plan` takes `ItemInstancePool` under `Inventory`) and #6555 (Oblivion FX sheets still get colliders) are filed. The runtime report was published at this close (#6608–#6617), led by #6608: a Skyrim exterior → interior transition loses the Vulkan device.
- **Tooling.** `scripts/target-size-guard.sh` caps `target/` at 100 GiB after it reached about 390 GB (`588a923aa`). The audit-sync baseline moved (`670f81917`).
- **Closeout.** 52 issues closed in the window. 23 have no closing-keyword commit in the range, and all 23 carry a close comment naming their fix (most landed in Session 106 and were closed on 10-30). Eight orphan candidates are still open, all on purpose: #5959, #6316, #6422 (Concentrated Fire), #6531 and #6533–#6535 (waiting for review), and #6600 (later exporter phases). The audit-skill validator found one stale placeholder path in `path-tracing.md` and an owner-less `linear_capture.rs`; both are fixed. The close also found that **CI on `main` has been red since 2026-10-24** in three jobs: clippy (#6582), smoke contracts (#6589) and the lock-order detector (#6561, plus #6618, a second cycle in `material_dump`'s test, filed at this close). ROADMAP still called clippy and the lock-order lane clean. All four were fixed at the close (`3c9dca757`, `2b9571e02`, `836bb578d`, `72673394b`), and the three commands pass locally. The ROADMAP's M-LIGHT block had been inserted inside the bench-of-record section, and now follows it. The bench-of-record (`d9a201c71`) is 518 commits old and was not re-run.

Net: tests 11 600 → 11 719 passing (+119; 382 ignored), Rust LOC non-test 874 937 → 886 562 (+11 625), total 932 331 → 944 131 (+11 800), files 1620 → 1642 (1517 → 1538 outside `tests/`), workspace members 35 → 35, issue directories 6493 → 6561. No bench of record was run; M-LIGHT's Phase 1b baseline is recorded in ROADMAP.

---

## Session 106 — "The Producers": M43 closes with the Story Manager's producers, NPC-to-NPC conversations and crafting built for it, terrain LOD and the geometry pool get a calibration pass, and two audits' fix waves drain  (2026-10-26 → 2026-10-30, `084771026..b03a4f79a`, 167 commits)

Session 105 closed with M43 (quests and dialogue) still listing Story Manager producers it could not raise. This session ran them to ground: every producer whose real quests read a slot got built, and the three that needed gameplay the engine lacked (item drop, spell casting, crafting) got that gameplay. In parallel, terrain LOD got its calibration pass, the geometry pool grew admission tiers, and the 10-27 and 10-28 audits' findings were fixed as they were filed.

- **M43 closes (2026-10-30, #5366).** The Story Manager honors *Num quests to run* and *Max concurrent quests* (`f20df0640`). `ADIA` gates 786 Skyrim and 298 FO4 SM-started quests and had no producer, so NPC-to-NPC random conversations now run the CK's rules, hold the pair, walk the initiator over and release them with the scene (`79e095131`, `b0591ba88`; live-gated on Whiterun by `5a79eb7eb`). `LEVL`, `ASSU`, `AIPL`, `SKIL`, `JAIL`, `CHRR` and FO4's `LCLD` producers joined (`dd6f90039`, `9c6c37cd0`, `6298eda29`). Three more needed new gameplay: an inventory Drop action raising `REMP`, a caster on `cast_spell` raising `CAST` (which leaves `R2` unset, as the CK documents, `b03a4f79a`), and Skyrim crafting at a workbench with `CRFT` (`851636a13`, `2a7121ff2`). The native dialogue page names its speaker (`041d57333`). What M43 leaves to other milestones is named in its ROADMAP row.
- **Terrain, grass and the geometry pool.** Authored LOD quads are swallowed by any selected coarser quad (#6053), boundary synth blocks wear their quad's baked `.btr` colours, and synth blocks stop decoding LAND normals unsigned, which lit flat ground edge-on (`398a6b525`). Skyrim's LOD ground gain is calibrated on 24 boxes to 0.36, and FNV and FO4 baked LOD ground measured at 1.0 (`08424bf29`, `d18085681`). Near terrain softens toward the LOD look (`terrain.soften`, `e71451d08`) and temperate grass is taller and wider (`c9433d501`). The geometry pool caps rose to 7M vertices / 28M indices, with headroom reserved for terrain, water and actors and admission tiers on top (`ab9d46d18`, `bb97be77c`, `22d6e1a80`).
- **Renderer tooling and the fire pass.** `--bench-capture-every` writes a PNG sequence from inside the renderer (`f7194719f`). The fire, smoke and explosions pass (#6531, tracking) opened with a Phase 0 survey, a corrected plan and a per-pass GPU baseline (`6870da13c`), plus a real-content baseline scene (`b575471ff`).
- **The 10-27 and 10-28 audit waves.** Tech-debt: `PlayerEntity::get` replaces 66 hand-spelled player reads (#6362), `Inventory::count_of` replaces eleven held-count sums (#6363), dead items and parameters are deleted (#6395–#6399), and `npc_spawn`, `inventory`, `obscript_effects`, `register_update_systems` and `mq101_conformance` split while `gpu_timers` becomes a table (#6355–#6360). Concurrency: five guard-held re-entry and ordering bugs (#6443–#6447). Exterior and water: shore direction, god-ray cloud shadow and shared IOR (#6415, #6418–#6420), the Creation-era WTHR decoder unified across Skyrim, FO4, FO76 and Starfield (#6223), and global FormIDs resolve through a generation-keyed entity index (#6338). Decode: BPND at xEdit's offsets (#6448), the WEAP VATS to-hit at DNAM@40 (#6449), FACT CRVA cut points (#6516), the Skyrim *Use Keywords* template bit (#6515). Runtime: the five runtime baselines were refreshed in one run with their moves attributed (#6498, #6499), and `capture.sh` stops orphaning an Xvfb per capture (#6503).
- **Actors and scripting.** The M47.3 tail adds Oblivion `IsPlayerInJail` and `GetWeaponAnimType` (`fa2870a56`, `16b0235be`), and ten FO3/FNV script getters are CTDA functions read through the VM's own bodies (#6460). Package fixes: a Find arrival queues through `PendingFragmentActivations` (#6466), a UseWeapon volley ends when its shooter is incapacitated (#6467), and Flee and Ambush install only from fully modelled conditions (#6468). `vats.enter` shares the key's gates (#6469). A corpse builds its ragdoll after its cell's references finish loading (#6133), and the NIF import registry holds eviction off during a cell load (#6114). Spawn plays a model's own idle (#6471), the race skin stops repainting Oblivion's underwear (#6477), unlit VFX sheets stop synthesizing colliders (#6459), FO4 "Use Land Data" children inherit their parent's landscape (#6464), and FNV `MSET` media sets decode (`9ee802d57`).
- **Closeout.** 165 issues closed in the window; 44 have no keyword commit in the range, and all 44 carry a close comment naming the landing commit (most landed before the window). Eight candidates are named in an added comment and still open, all legitimately: #3301, #3816 (FNV `MSET` is decoded; Skyrim `MUSC`/`MUST` and Oblivion `RDMD` are not), #4137, #5959, #6143, #6316, #6350 (VATS umbrella) and #6531 (fire tracking). The audit-skill validator found this session's file splits (`npc_spawn`, `inventory`, `obscript_effects`, `boot/schedule/update`, `mq101_conformance`) still named as files in about forty skill and doc sites; they now point at the directories, and the owner map gains a `crafting.rs` row. At HEAD the ROADMAP stood at 803 lines against its 800-line ceiling, which failed the hygiene test; the close trims it to 798. The bench-of-record (`d9a201c71`) is 399 commits old and was not re-run.

Net: tests 11 461 → 11 600 passing (+139; 380 ignored), Rust LOC non-test 868 742 → 874 937 (+6 195), total 925 830 → 932 331 (+6 501), files 1588 → 1620 (1486 → 1517 outside `tests/`), workspace members 35 → 35, issue directories 6398 → 6493. No bench was run.

---

## Session 105 — "The Abyss": VATS gets its first live loop, water gains waves, shores and god rays, a CHARAL audit is fixed the day it is filed, and the audit wave keeps draining  (2026-10-24 → 2026-10-26, `fcd1cce4a..870722b99`, 151 commits)

Session 104 left two open edges: Fallout's VATS was only AP formulas, and water was still a flat plane with a coastline problem. This session built the VATS runtime's first three phases on FNV and FO3, took water from "calm plane" to waves, shores, river currents and underwater light shafts, and ran a CHARAL audit whose findings were filed and fixed within the same session. The 10-24 renderer and tech-debt audits kept draining alongside.

- **VATS and Action Points (#6350, open).** Each piece is mod-compatibility-first: every number resolves load-order GMST, then a compiled-in default. GMST lookup follows load order per EditorID (`824bb58c6`). BPTD decodes its full limb table and creatures link to it (`aebcc99a1`). WEAP decodes the real AP cost and base VATS to-hit from DNAM (`ff97cdd93`). `VatsModel` carries the `fVATS*` family and the to-hit chain (`077ff45d6`). The ActionPoints pool goes live with load-order-priced regen (`3dc16208e`), which makes `PoolRegenConfig` a production resource for the first time. The mode machine, key binding and world freeze (`818eba7f4`), the targeting scan, AP-charged queue and `vats.*` console (`7eb4de261`) and the live `vats-targeting.sh` gate (`59d69f763`) complete the loop. The to-hit operation order is reconstructed, not captured (#6403).
- **CHARAL audit of 2026-10-26 (#6422–#6436), fixed the same day.** The queue and confirm never checked AP, an unarmed scan priced parts at `f32::MAX`, and same-target shots overwrote each other: the queue now ends where the pool does, shots at one target fold into one `HitEvent`, and damage is priced per target (`1fb7e6f56`, `Refs #6422`). #6422 stays open for Concentrated Fire, which the GECK defines as the perk's accuracy and so needs the perk resolved. The VATS model is a `CharacterRulesProfile::vats()` row instead of a game test and a whole-profile comparison (#6423); `VatsModel::FALLOUT_NV` carries the six `fVATS*` settings FalloutNV.esm re-tunes, read with `probe_gmst_vats` (#6424); the crime and radiation-gauge rows, `install_crime_model`, the RAD gauge install and the `plugin_files` wiring behind the NV level cap are pinned, with a mutation check (#6426); the capture documents the VATS family and flags the AP restore-rate unit as unverified (#6425); "regen is inert" and "no crime system" are corrected at every site (#6374, #6376). #6427–#6436 are filed and open.
- **Water (WATAL).** Calm water drifts with the weather wind (`4f2596bf6`), exterior water meshes follow LAND's 128-unit lattice (`4a56fd9c7`), and calm water gets waves and shores plus a bed-aware river current from one bed field (`7dd294ee3`, `8647c1128`). Lake shores merge with the land (`ddaf122df`), swell refracts only toward the shore it is travelling to (`4427ce44f`, `53df201ea`), and the procedural noise hash is integer-exact, which removes the flat diamond tiles in Oblivion's cloud reflection (`e4e85a3cc`). Underwater god rays march the sun through the water column, break into radial streaks, and are blocked by occluders and by the sun path above the surface (`296d21912`, `067ce38ef`, `99475136b`, `baf2b78fd`). The caustic deposit builds up with depth and drops edge-on floor faces (`16df8e6a6`, `dc8091139`). Skyrim gets a W1 water traversal route (`ceaf85a54`), and FNV Lake Mead a real-data gate for authored dynamic bodies (`288ea59c4`). A water volume's depth follows the cell kind (#6135). VFX effect-shader sheets no longer synthesize solid colliders (`1efe39722`).
- **Renderer and terrain.** The shadow filter's correction lands only where the visible surface owns the reservoir slot (#6249) and the ReSTIR mover taint fires on the previous frame's occluder (#6250). The 10-24 renderer audit's findings (#6343–#6349, #6352) drain: a failed layout walk no longer leaves a pass on UNDEFINED images, the exterior sun's drift no longer re-keys the SVGF/caustic scene key, the terrain parallax march is bounded, and `byte_view` is the crate-wide buffer view. Terrain-LOD skirts hide the crack against full-detail terrain (`7eac91637`) and follow residency across block seams (#6409). The Fresnel, parallax and radial-blur clamp ranges are named constants (#6392).
- **Actors and world.** FO3/FNV body meshes take their race's body-section ICON skin (#6090), "Use Land Data" children inherit the parent landscape (#6089), precombine ownership decodes the FormID slot (#6088), and an actor's magic effects end when it dies (#6288). Oblivion placement LOD draws a city cell from its own `.lod` (#6098), the exterior worker no longer pre-parses models of refs a precombine absorbs (#6097, #6342), and a script-forced weather change made indoors applies without repainting the room's own lighting (#6309, #6406).
- **Tech-debt and audit infrastructure.** The ObScript command chain becomes one table in eight stages (#6139); `crates/audio/src/lib.rs`, `nif/import/types.rs` and five scripting functions split (#6140–#6142); the frame and Vulkan drivers are size-pinned (`Refs #6143`). Stale `file.rs:LINE` references are replaced by symbols (#6165, #6167–#6170). The audit ownership map is refreshed (`df33c84e5`), and `audit-gameplay` stops naming the retired `STILL_UNAUDITED` set.
- **Closeout.** 89 issues closed in the window. Ten have no keyword commit in the range; each carries a close comment or a keyword commit outside it. Six candidates are named in an added comment and still open, all legitimately: #3816 (REGN music types), #6143 (drivers pinned, not split), #6201 (blade length, partial), #6226 (`PlaySound`'s non-locational half), #6350 (VATS umbrella) and #6422 (Concentrated Fire). The bench-of-record (`d9a201c71`) is 231 commits old and was not re-run.

Net: tests 11 303 → 11 461 passing (+158; 371 ignored), Rust LOC non-test 856 033 → 868 742 (+12 709), total 912 672 → 925 830 (+13 158), files 1552 → 1588 (1451 → 1486 outside `tests/`), workspace members 35 → 35, issue directories 6298 → 6398. No bench was run.

---

## Session 104 — "The Fugitive": crime gets witnesses, bounties, guards and jail, six more AI package procedures run, and the audit fix wave keeps draining  (2026-10-22 → 2026-10-24, `4a1eee4c0..fcd1cce4a`, 77 commits)

Session 103 closed with the bench refreshed and the 10-19 / 10-21 / 10-23 audits partly drained. This session did two pieces of new gameplay and kept draining the audits. CHARAL's crime family went from a classifier to a loop that fines, calls the guards and jails the player. M42 grew from the ten procedures it had to the packages FNV's data actually uses.

- **Crime (CHARAL).** A witnessed Oblivion theft raises the bounty and marks the faction (`e63fa457d`); assault and murder join it (`39ffea9a8`). `PayFine`, `PayFineThief` and `GoToJail` run (`e161c45f3`), resting in a cell bed ends a sentence (`0c6cd46dc`), confiscated goods land in the jail's `StolenGoods` chest (`98d6eedfe`), and authored guard dialogue can read the bounty (`73924db73`). Guards rush a wanted player on sight (`99051a4eb`). Every game now records who saw a crime in the saved `CrimeKnowledge`, and a witnessed crime calls the guards (`1a67c9f30`). Skyrim and FO4 charge each witness's crime faction by its Crime tab (`4cfcee4b9`). `FORMAT_MAJOR` 117 → 119.
- **AI packages (M42).** FleeNotCombat (`b540b104a`), UseWeapon with `PKW3`/`PTD2` decoded (`10f8cbb91`), Accompany as a Follow (`4b31a415c`), Ambush on Guard with ambient hostility gated to its zone (`9aaf5e1cf`), UseItemAt on Eat's walk-and-sit (`7fded9423`) and Find, which hunts, takes, attacks, greets or activates its target (`fcd1cce4a`) all run. A diner standing above its seat marker now sits (`13d44148d`), and creatures stamped `CreatureActor` stay out of furniture (#5495). `m42-package-procedures.sh` gates these live on FNV (`f2aa5c5da`). CastMagic stays unimplemented: no FO3/FNV package uses it (`94aa9d6e2`).
- **Fallout and Oblivion play.** FO3/FNV/Oblivion result scripts run and FNV's second playable route (VCG02) moves on its own (`6db47b0e4`); the HUD gains the radiation gauge beside HP and AP (`e9b7bcead`); dialogue pages head with the player's prompt (`ab62bfe1b`); tuple-keyed saved maps write `[key, value]` pairs (`4156e68cd`); the runtime path's race head counts as the player's head part (`1d319a942`); a fall the KCC blocks asks the walkable probe (#5155).
- **Renderer and terrain.** Ground cover sways with a shared wind evaluation (`1ca5032ae`). A capacity-refused LOD upload is held back and retried (#6092), coarse terrain-LOD bands subdivide where they would reach the resident ring (#6094), a refused LOD sub-mesh group leaves the geometry pool (#6332), and a failed `initialize_layouts` leaks the pass only when its submit may be in flight (#6146).
- **Audit and tech-debt fixes.** The NIF block dispatcher splits into per-family dispatchers (#6144); `cell_loader/exterior.rs` splits along its three jobs (#6271, #6145); exe-relative asset resolution is stated once (#6274), one BC4 decoder serves the engine (#6272), push-constant blocks go through `byte_view` (#6270). Skyrim Argonians and Khajiit spawn with their tail rig (#5753), `GetIsVoiceType` is catalogued (#5750), a failed-gear hold-out covers every failed form (#5721), stale-payload salvage runs under the frame budget (#5715), and FO4 ragdoll bodies resolve to their actor (#6255). The 10-23 performance audit's cheap fixes (#6333–#6337) landed; the bench harness's `gpu_cloud_shadow` edit now carries a recorded disposition.
- **Closeout.** 121 issues closed in the window. 81 have no keyword commit in the range: 72 are cited by keyword commits outside it and the other 9 (#6147, #6149–#6156) carry a close comment naming `0539e07f8`. The 2 orphan candidates (#5802, #6053) are forward-looking references. The audit-skill gate caught two drifted symbols (`PrebakedHeadPart` → `HeadPartRoot`, a TSV column name) and one unrouted module (`byroredux/src/crime.rs`); all three fixed.

Net: tests 11 137 → 11 303 passing (+166; 366 ignored), Rust LOC non-test 845 629 → 856 033 (+10 404), total 902 067 → 912 672 (+10 605), files 1521 → 1552 (1420 → 1451 outside `tests/`), workspace members 35 → 35, issue directories 6292 → 6298. The bench of record `d9a201c71` is now 80 commits old (6 of them on renderer paths): no bench was run this session.

---

## Session 103 — "Bringing Out the Dead": corpses lie in their authored poses on every Bethesda rig family the data supports, terrain gains layer heights, height blending and parallax, clouds cast shadows, five audits drain, and the bench refresh finds HEAD slower than its control  (2026-10-19 → 2026-10-22, `9a55cad96..460c720cb`, 229 commits)

Session 102 closed with the ObScript VM finished and the 10-18 / 10-19 audits (save, ESM, streaming-deep, tech debt) published but mostly unfixed. This session drained those and the 10-21 audits (animation, physics, scripting, Starfield, tooling, UI), carried the XRGD corpse-pose work from Skyrim's humanoid to the other rig families, and opened the terrain-surface-detail track (TSD) alongside SKYAL's cloud shadows. It closed with the first bench-of-record refresh since 10-13, which a same-machine control turned into an open regression rather than a new baseline.

- **Corpses and ragdolls.** Skyrim's skeleton, draugr and creature rigs pose from XRGD (#6068, #6069); FO4 ragdolls decode convex-polytope and compound shapes and unwrap breakable joints (#6067), take their authored friction / restitution / damping (#6066), super mutant corpses pose (`28e1f413e`, refs #6065), and the live FO4 ragdoll smoke retires the stand-in capsule (#6070). FO3/FNV humanoid corpses lie in their XRGD pose (#6252). PushActorAway builds the ragdoll before releasing the actor (#6230); getting up replays the spawn idle and restores parked bone collision (#6231, #6326).
- **Terrain, sky and ground.** A new `terrain-height` crate derives per-layer height maps (TSD-1, part of #6195), splat layers height-blend (`ea45af067`, #6202–#6206) and near-camera parallax occlusion reads the blended height (part of #6197; TSD-4 design note, #6198). SKYAL gains a cloud-shadow map (`c231f5b5f`) that the effect-lit sun pass applies and interior caustics ignore (#6244, #6245). WTHR cloud, fog and colour fields decode per xEdit across games (#6036–#6042, #6258); FO4 MNAM-only landscape TXSTs resolve through their BGSM (#6199, #6246); FO4's Commonwealth grows arid ground cover (`1a2330361`); LAND colliders carry their LTEX Havok material (part of #6048, #6329). Loose `Data\` files override archives (#6200, #6243, #6330).
- **Streaming, save and ESM audits.** Streaming-deep fixes #6100–#6132 (lock-order walks, BLAS for bound skins, texture-ref release, one load-order parse per door transition, partial-scene reporting, Starfield ACBS / RACE skeleton / per-kind FormID spaces). Save: eviction parks script state, packages, corpse poses, magic effects and trap timers (#6071–#6074, #6085); a refused or replaced load no longer leaks the outgoing session (#6081, #6083, #6238, #6239); scripted motion types move to a FormID ledger (#6237); the schema fingerprint is pinned against row reorders (#6296). ESM: WATR SNAM, WRLD flags and children, XCLC Hide Quad, CHAL and Fallout 76 RACE / ACBS (#6043–#6049, #6240, #6297–#6299).
- **Animation, physics, scripting and audio.** Per-game creature idle/walk clips (#6078, #6100), PSDT weekday / minutes / day-of-month (#6079, #6210, #6257), Havok reference-frame yaw (#6241), contact-force subscriptions in one rule (#6325). ObScript: printf, message-box queue and FormID-ordered quest scripts (#6012–#6014), GameMode skips unloaded references (#6220), typed natives and truncated globals (#6215, #6216), Oblivion's quest-level gate functions catalogued (#5778, #6251), challenges (#6265, #6266), New Vegas level cap per add-on (#6227). Scripted `PlayMusic` streams on its own layer (`567bfe593`).
- **Tech-debt sweep.** The 10-19 tech-debt audit closed across #6147–#6156, #6172–#6194: hub splits re-routed in the audit skills, dead items and unread ObScript ledger state removed (`FORMAT_MAJOR` 117, `GetTalkedToPC` wired), ESM decoders read through `SubReader`, real-data tests resolve through `test_paths` with a ratchet over the 49 files still hardcoding the dev path, and the skeever ragdoll probe became a pinned test.
- **Measurement.** The bench of record is refreshed at `d9a201c71` against a same-machine control of `a3a7a43b0`: HEAD is 1–9% slower on every scene, +0.99 ms TAA on the content-identical Cornell; the SVGF growth equals the new shadow-filter bracket and the `gpu_main` growth is unattributed (R6a-regress-23). The combustion-lab golden was regenerated and the cube golden confirmed; the teardown SIGSEGV did not reproduce on three scenes and its tracker closed. The pin runner counts passes from summaries (#6319) and four closed-HIGH guards were pinned (#6224).
- **Closeout.** 281 issues closed in the window. 88 have no keyword commit in the range: 70 are cited by keyword commits outside it and the other 18 carry close comments naming their commit or disposition. The 16 orphan candidates are all `part of` / `Refs` partials or forward references. Workspace clippy was red on one `head_look` lint from `c10c48cca`, fixed at the close (`460c720cb`); the lock-order detector is clean on `byroredux` and `byroredux-scripting`; the audit-skill gate is clean.

Net: tests 10 847 → 11 137 passing (+290; 364 ignored), Rust LOC non-test 826 509 → 845 629 (+19 120), total 881 536 → 902 067 (+20 531), files 1503 → 1521 (1406 → 1420 outside `tests/`), workspace members 34 → 35, issue dirs 6100 → 6292; bench refreshed at `d9a201c71` (R6a-stale-29 closed, R6a-regress-23 opened).

---

## Session 102 — "Fail Safe": the ObScript VM closes out, and three audits' worth of scripting fixes make every unreadable input decline instead of guess  (2026-10-18 → 2026-10-19, `b95b5a8b4..e4810c125`, 109 commits)

Session 101 closed with M47.3's quest scripts running getters and their first actions. This session finished that VM: the object-script blocks, the expression-grammar fixes, the effect bridge, the caster runtime and a New Vegas challenge system. Then the 10-17 and 10-18 audits arrived. The scripting ones (#5971–#6026) were all one failure shape: a runtime that guessed, panicked or ran unbounded on input it did not model. The fixes made each of those fail closed. The session ended with the FNV audit's hygiene fixes. It also left two `byroredux-plugin` hygiene tests red, which this close found and fixed.

- **M47.3 ObScript VM, closed.** One host (`ObScriptCommandHost`) now serves a quest, a placed reference or an inventory item. Object scripts run `GameMode`, `OnLoad`, `OnDeath`, `OnActivate`, the three trigger blocks, `OnHit`/`OnHitWith`, combat and package blocks, and the item blocks (`da2676b70`, `e4e0308bd`, `699d0dcac`, `e1c4d0b52`). Three expression-grammar gaps are fixed: calls on a reference, remote variables and reference literals (`77b246f12`, `72fd96dfe`). An effect bridge lowers about 60 commands onto the Papyrus effect runtime (`70832c690`). Placement, image-space, `PlayGroup`, caster, swimming, hit-shader, trap and `CreateFullActorCopy` commands landed (`6b2f78584`, `04ffd8ac7`, `f3380f6c8`, `4b99e2393`, `8d32b3fe9`), as did a New Vegas challenge system (`317320437`). `docs/smoke-tests/m47-3-obscript.sh` gates it live on FNV. The VM models about 96% / 93% / 94% of call-site lines on FNV / FO3 / Oblivion. `FORMAT_MAJOR` went 110 → 112 (#6050).
- **Scripting audit fix wave (#5971–#5995, #5998–#6008, #6015–#6026).**
  - *Decline instead of guess:* Int division and non-integral `SetValueInt` (#5974), compound assignment to a local (#5976), a mixed provider script (#6021), fragments whose barriers exceed the runtime (#6022), and unmodeled CTDA indices per game (#5990 earlier, #6015 for ObScript ids).
  - *Fail closed:* scene, quest-log, objective-target and trigger gates on an unreadable term (#5993). A VMAD `None` property is absent, not form 0 (#5971). A VM reference script with no FormID declines (#5998).
  - *Bounded:* .pex decompile once per script (#5999), alias-script checks budgeted per uncached script (#6001), checkers inside the panic net (#6000), `If`/`ElseIf` bounded by their payload (#6016), provider ModEvent fan-out and per-frame map hardened (#6018–#6025), compat findings budgeted (#6024).
  - *Correctness of delivery:* `OnHit` runs after every `HitEvent` producer (#5991), a hit the frame budget cannot start is deferred (#5987), a quest advances once per trigger volume per frame (#5995), `GetTriggerObjectCount` counts the player (#5992), every `OnActivate` consumer honours `NativeActivation` (#5994).
  - *Alias fills and Story Manager:* location-alias scoping and binding order (#6002, #6004), Reserves / Allow Reserved on FromEvent fills (#6006), pool marks written after the stages guard is released (#6003), scene-trigger conditions evaluated before it (#6008), a topic click speaks the offered INFO (#6007).
  - *Locks:* #5986 makes the nested-lock inventory true.
- **FNV audit fixes (#6050–#6060).** A scripted Dialogue package the installer declines no longer wins selection (#6051). The FNV gates can dismiss a boot-time force-greet (#6052). A capacity-starved LOD ring reports stopped, not settled (#6054). The smoke gates honour the SKIP=77 contract (#6057), and the soak gate tolerates ground-cover growth (#6058). A dropped `AddSpell`/`RemoveSpell` logs once (#6059). `audit-fnv` no longer expects `stats` to return to baseline (#6060).
- **Renderer, ECS and NIFAL.** The volumetrics audit sweep (#5947–#5949, #5951–#5953). `EyeEnvmap` (kind 16) is shaded and MLP `refraction_scale` consumed (#5961). The authored shader type crosses the NIFAL boundary (#4256). A Skyrim `EyeEnvmap` matrix label corrected (`7c8b9c337`). The shadow filter is leaked rather than freed while its submit may be in flight (#6063). `head_look` and `magic_shader` walk `Children` before `Name`/`Material` to keep lock order (#6062). The environment installer's sky textures are flushed (#6026).
- **Content, actors and physics.** WTHS weathers are synthesized from instance values (#5627). A facegeom-less NPC head is built from the race's base head parts (#5408). Skyrim+ `.fuz` dialogue voice decodes (#5912). Oblivion child worldspaces take their parent's LAND (#5505). The baked-LOD lattice origin reads `lodsettings\<ws>.lod` (#2586). CDB texture-set slots inherit down the Parent chain (#5502, partial). FO4 skeleton ragdolls and ghoul corpses are posed from XRGD (#5015). Multibody link damping is `-c·I·ω` (#5697). The FO3 restore's first solve is gated on zero recoveries (#4772).
- **Audits published.** Physics and renderer (10-18), FNV (10-18), Starfield compatibility, and the streaming-deep summary.
- **Closeout.** 95 issues closed in the window. 25 have no keyword commit in the range. 22 were fixed with keyword commits in Session 101, and 3 are #3807, #5015 and #5905; no close comments were posted. The orphan audit lists #3398 and #5502 (forward-looking). The audit-skill gate found one stale symbol (`QuestCommandHost` → `ObScriptCommandHost` in `audit-scripting`), now fixed. `byroredux-plugin` has two failing hygiene tests from `317320437` (`challenge.rs` / `music.rs` redeclare a local `SubRecord` builder, and `parse_musc` takes no remap), fixed at the close (the two modules use the shared `test_support::sub`, and `parse_musc` is listed in `EXEMPT_NO_U32_READS`). Clippy and the ABBA lane were not re-run.

Net: tests 10 521 → 10 847 passing (+326; 343 ignored), Rust LOC non-test 802 466 → 826 509 (+24 043), total 856 619 → 881 536 (+24 917), files 1466 → 1503 (1371 → 1406 outside `tests/`), issue dirs 5984 → 6100; no bench re-run (R6a-stale-29, now 515 commits).

---

## Session 101 — "Apollo 13": the audit fix wave drains across ten subsystems, ObScript quest scripts gain getters and their first actions, the REFR rotation convention comes home, and the first Linux alpha pipeline lands  (2026-10-15 → 2026-10-18, `9e11eb1f..ac0d19f3`, 170 commits)

Session 100 closed with the 10-14 to 10-17 audits (gameplay, Papyrus frontends, parsers, UI, renderer volumetrics) published and mostly unfixed. This session drained them, then spent its last three commits on the M47.3 ObScript runtime and on shipping binaries. About 100 of the commits are unnumbered conventional-style fixes, docs and pins, grouped here by subsystem rather than listed.

- **Gameplay audit (#5858–#5876).** A bleedout with no recovery time saves as `None` rather than an infinite float, and an actor evicted mid-bleedout comes back still down (#5858, #5859). Death tears down the behavior graph and retires the package (#5861). Script `Health` writes reach the death edge, and removing an equipped item unequips it (#5862). A blocked activation is refused before the key is spent, and script-activated load doors open (#5865). A script's ownership change reaches the theft rule (#5866). A conversation ends when its partner dies, bleeds out or fights (#5867). Plain item stacks fold into one inventory row per form (#5871). Trap hits queue and land in `Update` (#5872). The player is told about XP, level-ups and banked rewards (#5874). Projectile and trap hits no longer overwrite a same-frame `HitEvent` (#5860).
- **Character rules (#5913–#5920).** A Skyrim level banks its perk and Health/Magicka/Stamina pick (#5916). Skyrim auto-calc NPC pools gain the class/level term (#5914). Fallout's XP curve and level cap read their authored GMSTs (#5915). The player receives the Player `NPC_`'s own perks (#5920). Level-up skill points read base Intelligence (#5917), and the level roll is bounded for fractional XP curves (#5918). A scripted `AddItem` to the player raises the pickup notice (#5913). A scripted-faction ledger restores before the reload re-spawns the cell (#5919). Around these sit a dozen unnumbered `fix(character)` / `docs(character)` commits: level-reward queries centralised, level-up spending validated, Skyrim skill-allocation ties reversed, NPC morality seeded.
- **Papyrus frontends and VM bounds.** `\` line continuation is a lexer rule, so comments and strings own their backslashes, and spans index the caller's own text (#5881, #5884, #5885). The decompiler lowers `Auto Const` / `Auto Conditional` from the backing variable (#5882), and the pex corpus smoke is now a real gate. The VM stops panicking or aborting on `i32::MIN % -1` (#5982), `Array.Remove` overflow (#5981), unbounded stored-variable depth (#5983), the fragment continuation queue (#5984), statements lowered across inlined callees (#5970), and mod message precision (#6011). A reference's provider `OnInit` runs once, not on every respawn (#6017).
- **Parser audit.** Havok: FO4 `hkaLosslessCompressedAnimation` clips decode (#5897), one bad clip no longer costs a placed object its whole graph (#5898), and the behavior-graph decode is bounded against cyclic and fanned-out pointers, looping triggers and nesting blow-up (#5891–#5895). FO3+ `bhkConstraintMotorCInfo` tails are consumed on Ragdoll, LimitedHinge and Prismatic (#5960). Every SWF decode is gated on the declared-length ceiling (#5966, #5967). The FO3/FNV menu-XML, BSA, BGSM and FO4 Havok corpora got parse gates (`3404e4f85`, `ce008af1c`, `c5a0b98c6`, #5896), and the real-data corpus lane went manual-only.
- **Renderer.** The ReSTIR temporal gate compares surface planes instead of view-ray distance (`17e0b7464`) and finds a jittered silhouette's surface in the 3×3 neighbourhood (`6110b6078`). SVGF progressive accumulation no longer waits for every NPC to stand still (`3f8194117`), its history age stops counting past what a floored EMA holds (`1092b5b9e`), and the history is invalidated on material and sky changes (`24eb7dba8`). Raw ReSTIR views survive glass (`2e7d5bead`). The volumetrics audit's fixes: fog dirty range widened before the fallible uploads (#5958), a non-finite scrub and fp16 clamp at the integrate store (#5957), skip-clear latches promoted after `queue_submit` (#5956), and buffers tracked before initialisation (`67476a5d7`). `r.dbg` edits the `DBG_*` mask at runtime (`458a84e2f`). The lock-order findings #5954 and #5955 (a `MeshHandle` / `PhysicsWorld` guard held across other reads) are fixed.
- **Exterior and streaming tail.** The LOD grid origin and object-LOD paths key on the LOD source worldspace (#5496). A SCOL whose combined mesh is in no archive draws the derived CM, or expands (#5523). A corrupt saved player pose is refused (#5530). Oblivion dialogue resolves its race/sex `.mp3` voice (#5526). The `.mat` and CDB decoders share one settings capture (#5525). Climates apply in Show-Sky interiors (`34a820ceb`), and TES5/FO4 `XCCM` is a REGN reference rather than a climate (#5463).
- **Dialogue and AI.** INFOs with unmodeled conditions decline (`bd85de5ea`), declined dialogue packages are skipped, delayed package references retry, and actors walk to distant eat and sleep seats (`14e3144cf`).
- **Rotation convention.** The multi-axis REFR Euler product is back to Gamebryo's `FromEulerAnglesXYZ` (`2a8b8e505`). The 2026-05-26 flip to the ZYX product had read OpenMW's `osg::Quat` expression as a Hamilton product; OSG multiplies in reverse order, so OpenMW agrees with XYZ, as do the `efd.lib` disassembly and the CK wiki. About 30% of FNV interior REFRs (every multi-axis one) had been misplaced for 4.5 months. Z-only cells could never arbitrate the dispute. The other three modes stay as `--rotation-mode` A/B knobs.
- **M47.3 phase 2 (`7065cd9aa`, `ac0d19f35`).** `z` arguments are 64-bit float literals (five FNV quest scripts had been `Malformed`). Getters route to the M47.1 condition evaluator, because an ObScript getter's id is `0x1000` + its CTDA function index. FO3/FNV objective and quest commands run, and the authored `QUST` delay plus `SetQuestDelay` set each script's cadence (saved). `Enable`, `Disable`, `GetDisabled`, `MoveTo` and `EVP` lower onto the sinks the Papyrus effects use. The host models ~33% of FNV quest-script call sites (12% before) and 44% of Oblivion's. `ac0d19f35` also fixes a lock-order inversion from the first commit: starting a quest from `SetObjectiveDisplayed` read `QuestDefinitionRegistry` while holding `QuestStageState`.
- **Release pipeline (`13877d3ce`, `da3f62128`).** A `v0.*` tag on a green main commit builds the binaries on ubuntu-22.04, smoke-tests them without a GPU, and publishes a pre-release tarball with licences and `SHA256SUMS`. It adds `LICENSE`, `THIRD_PARTY_NOTICES`, `--version` / `--help`, and `docs/releasing.md`. The launcher's crash report keeps the engine's last stderr lines. `/session-close` now ends by offering the tag.
- **Tech-debt splits.** `fragment/vm.rs` splits by Papyrus API family (#5800), `translate/effects.rs` into model, lowering and per-family prims (#5801), `evaluate_function`'s arm bodies by evaluator family (#5804), and shader constant rows name their constant once (#5808). The crime and ownership subsystems install and save their own state (#5802, first slice; open).
- **Closeout.** 266 issues closed in the window. 157 have no closing-keyword commit: 59 are named in some commit body without the keyword, and 98 in none; the close comments are the open item below. The orphan audit lists four open issues named in added comments (#5802, #5912, #5961, #5989). All four are forward-looking and stay open. The audit-skill gate reported five stale symbols and fixed them in `audit-esm`, `audit-fnv`, `audit-renderer`, `audit-papyrus` and `audit-legacy-compat`. The last also still described the reverted ZYX convention as the shipping one.

Net: tests 10 321 → 10 521 (+200; 334 ignored), Rust LOC non-test 789 469 → 802 466 (+12 997), total 842 969 → 856 619 (+13 650), files 1415 → 1466 (1320 → 1371 outside `tests/`), issue dirs 5818 → 5984; no bench re-run (R6a-stale-29, now 405 commits); clippy and the ABBA lane were not re-run.

---

## Session 100 — "Raiders of the Lost Ark": M47.2's native wave arms the traps and runs Fallout 4's behavior graphs, the grass gets Skyrim's reach, and four audits feed a hygiene fix wave that left the test build broken until the close  (2026-10-13 → 2026-10-15, `4afa43db..d7c47d74` + closeout, 231 commits)

Session 99 closed with a bounded Papyrus interpreter behind the fragment lowering and its cost census open. This session first bounded that cost (#5763), then spent ~80 commits adding the natives the interpreter still declined. That work drove scripts into subsystems the engine did not yet have: behavior graphs, projectiles, trap physics. A renderer, an ECS and an Oblivion audit on 10-14 and a tech-debt audit on 10-15 then fed a ~60-commit fix wave. The wave's last three commits (a `save_io` / `esm/cell` / `condition.rs` split, an `upload_ctx!` sweep and a metrics-snapshot dedup) landed with the bin, `debug-ui` and `scripting` test targets failing to compile, which nobody saw until this close.

- **Papyrus interpreter, bounded.** #5763 gives the four interpreter systems a shared 10 000-statement frame allowance. A run that has not started yet is deferred, and one in progress yields, so a runaway frame fell from 13.6 ms to 1.4 ms (`195e3b4ef`). #5791 caps VM arrays at 512 elements and strings at 4 KiB, closing the tech-debt audit's one HIGH (`5c3c5758d`). #5681 caps `Utility.Wait` on the fragment path.
- **M47.2 natives.** Quest-alias scripts run on the VM (`caa81f212`). Further natives cover distance, custom, remote and hit events, `PlaceAtMe`, `SetLinkedRef`, `RefCollectionAlias`, `AdvanceSkill`, crime factions, ownership, help messages, `InputEnableLayer`, and terminal and perk fragments. Skyrim NPC and player skills are populated from the UESP CLAS formula (`7c740eca0`). Fallout 4 and Starfield quest-stage fragments bind through the VMAD version-6 walker: 7 150 fragments on FO4 and 10 202 on Starfield (`b649087ef`). With namespaced script resolution, Starfield's FC05 runs live (`e5c0bac60`). Scripted Skyrim references that run a script went 52.9% → 75.4% (`e2a234c6e`). The snapshot format went `FORMAT_MAJOR` 71 → 104.
- **Traps, projectiles, behavior graphs.** `Weapon.Fire` launches a PROJ-driven projectile that sweeps and hurts (`9e6c44cea`). Dart traps, bear traps and the swinging blade run, through trap hits, activate-parent wiring and node colliders that follow animated nodes (`6db3805a5`, `745d64830`, `fa1473e25`). HitEvent consumers now run after every producer (`ee6468fd1`). The `hkx` reader decodes Fallout 4's Havok 2014 data: all 328 behavior graphs, 13 133 of 14 000 clips and all 121 skeletons (`60082cc55`, `a7bbba273`). The graph runtime evaluates the full generator tree: blenders, sync groups, nested machines and modifiers (`49529db7c`). FO4 actors stand in their archetype idle, run `PlayAnimation` through their graph, and move by the reference-frame root motion (`3bb6806b5`, `df6ad0410`, `e8026e737`). A Skyrim humanoid corpse is posed from its XRGD before its ragdoll activates (#5015, partial, `18b3d87a7`).
- **Exterior.** The grass overhaul has eight commits:
  - every game gets Skyrim's 7000–8000 fade, and only chunks in the view wedge stay resident (`b731b01f5`);
  - per-chunk 3/2/1-segment LOD with geomorphing (`af8323881`);
  - the blade tier takes its density from authored GRAS data (`592f31b87`);
  - authored models grow only where LTEX lists them (#4906).

  Skyrim's distant forests draw from the `.btt`/`.lst` tree-LOD family, 43 333 trees on Tamriel (#4913). Starfield pack-ins instance their template cell, which restores 12 218 placements on Cydonia (#5489).
- **Renderer.** The visible surface alone owns the ReSTIR shadow-ratio reservoir. On FO4's Third Rail, 26% of lit pixels had been losing their history each frame (`c2647d468`). The 10-14 renderer audit then found this fix reads a `writeonly` binding (#5765, HIGH, open). GI hemisphere sampling moved to a dithered sequence (`0b56f1133`).
- **Audit fix wave.** The 10-14 audits filed renderer 1H/1M/11L, ECS 0H/1M/1L and Oblivion 0H/1M/12L. The 10-15 tech-debt audit filed 1H/8M/62L (#5804–#5857). The fixes:
  - duplication consolidated into one home each, #5587–#5593 and #5792–#5823 (NIF shape-cull gate, tangent synthesizers, NPC finalize tail, WATR decode, Papyrus dispatch tails, `upload_ctx!`, `EsmReader::for_each_record`);
  - monolith splits: `effects.rs` (#5468), `components.rs` (#5467), and `save_io.rs`, `esm/cell` and `condition.rs` (`d7c47d741`);
  - doc and skill rot (#5825–#5840);
  - bare literals named (#5844–#5848);
  - gates: the combustion-lab golden regenerated and its lane scheduled nightly (#5854), closed-HIGH real-data pins run nightly (#5799), one-liner examples folded into `inspect.rs` (#5856).

  Older tails closed too: #5009, #5010, #5011, #5029, #5033, #5059, #5460–#5471, #5705–#5709, #5718/#5719, and Skyrim `.fuz` re-identified as xWMA (#5464).
- **Closeout repairs.** HEAD `d7c47d741` did not build its tests:
  - f64a299ec changed `gpu_pass_upper_bound_ms` to take a `BTreeMap`, but its test still passed a `Vec`;
  - the `save_io` split made five `live_load` items private while the hub still re-exported them to tests;
  - the `condition/tests.rs` split duplicated its imports;
  - an MQ101 example needed a named lifetime.

  The `upload_ctx!` sweep also left 22 bin warnings: dead `allocator` bindings, kept as `is_none()` guards where they were early returns. And `c528f4dc3` had slid a helper between `spawn_synth_child` and its `#[allow(clippy::too_many_arguments)]`, which turned the blocking clippy gate red. Two guards were red behind the compile errors:
  - the save shape fingerprint moved only because `PlayerPose` changed files. A path-stripped dump at both commits is identical, so the baseline was refreshed without a bump;
  - the scripting example ceiling had been passed by the MQ101 restructure, so it was re-measured.
- **Closeout.** 139 issues closed in the window. 43 had no closing-keyword commit: 38 were bare siblings in `Fix #A #B` lines and already carried close comments, and five got one now (#5469, #5606, #5741, #5742, #5784). The orphan audit found #5585 and #5805 fixed by the split without a keyword, now closed. #5804 is half done (split landed, catalog `ROWS` table not) and stays open. The audit-skill path gate lost `perk_list.rs` with #5610 and was re-pointed.

Net: tests 9963 → 10 321 (+358; 322 ignored), Rust LOC non-test 757 360 → 789 469 (+32 109), total 810 405 → 842 969 (+32 564), files 1289 → 1415 (1196 → 1320 outside `tests/`), issue dirs 5724 → 5818; no bench re-run (R6a-stale-29, 233 commits).

---

## Session 99 — "Short Circuit": the audit tail drains, and M47.2 puts a bounded Papyrus interpreter behind the fragment lowering and runs reference scripts on it  (2026-10-12 → 2026-10-13, `9b2f1318..a3a7a43b`, 134 commits)

Session 98 closed with the 10-11/10-12 audit bundle mostly fixed and M47.2 (the full scripting runtime) still on the board. This session finished the bundle's tail (49 issues behind `Fix #N` commits), then spent 80 commits on M47.2. The milestone was closed against its design checklist on 10-12. A follow-up pass over 10-12/13 then did the thing the checklist had parked: it interpreted the Papyrus the recognizer chain declines, instead of dropping it.

- **Papyrus interpreter (M47.2).** `fragment/vm.rs` interprets a decompiled fragment's AST when the effect lowering declines it: locals, loops, arrays, computed values, quest-script functions that return values (`e766d3147`). It owns control flow and values only. Every native still goes through the effect runtime, rewritten with its evaluated operands and classified by the lowering's own primitive table. Waits suspend the whole call chain and resume innermost-first (`20acec55d`). Script states, string and object variables and declared defaults follow the CK pages (`4cfdc525b`, `852c61078`). Scene and topic-info fragments share the quest fallback (`2362a2a2a`), and package `PF_` fragments run on it too (`fb0fff11c`). FO4 structs, array methods and timers, the global functions and the Math natives were added last.
- **Reference scripts.** A script on a placed reference that no recognizer models now runs on the VM when every handler it has passes the check (`5f1671e59`). It gets OnInit/OnLoad/OnCellLoad, OnActivate, OnTrigger*, OnCellAttach, OnDeath and OnHit, update registrations, and calls through to other references' scripts. Its variables live in the saved stores under the reference's FormID. The snapshot format went `FORMAT_MAJOR` 38 → 71 across the pass.
- **Coverage.** `0c6fe4d34` makes the `.pex` decompiler declare user locals, which restores the fragment lowering that #5638 had broken (Skyrim 18.1% → 44.1%). The milestone closed at 58.2% of 43,818 behavioral Skyrim + FO4 + Starfield fragments. The last commits report Skyrim 81.1% and FO4 72.1% lowered + interpreted. Skyrim scripted references running a script went 7.5% → 20.1%.
- **Subsystems the fragments needed.** Perk entry-point composition, with the PERK `EPFT`/`EPFD` decode fixed against xEdit's layout (`0ea4a87d4`). LCTN locations, location aliases and cleared locations (`6f6a9eb3d`, `a6d1f2e44`). RELA relationships (`87e43246c`). Level-up points and perks, and kill experience (`38539eee8`, `dbe562c1f`). FNV Damage Threshold, with the FO3/FNV ARMO `DNAM` fix (`52b59e43d`). Essential and protected actors bleed out (`dd843f9e6`, gated by the new `m47-2-bleedout.sh`). Also encumbrance, barter, script messages, map markers, ghosts, reference keywords, script-raised story events and Created Object "At" aliases. M47.3 gained `Message`/`MessageBox`/`GetButtonPressed` (`5182f7817`).
- **Audit tail.** The scripting audit: dead `PerkRecord.perk_flags` dropped (#5623), core compiled without `parallel-scheduler` in the test lane (#5624), a golden gate in rt-correctness (#5625), force-greet re-reads the open conversation per open (#5642), Story Manager tree build linear with a capped explicit stack (#5643), a DIAL override folds its INFOs in one pass (#5644), `GetRandomPercent` never enters the subject pre-filter (#5645). Parsers, UI and tooling: the CDB silent degradations warn (#5672), impact positions come from the contact manifold (#5675), `.pex` property user flags lower to `PropertyFlags` (#5685), WTHS DIFF nesting is capped (#5687), Oblivion ARMO BMDT is the u16 (#5696), dry-link damping stops wiping placed currents (#5698–#5700). Doc and skill rot: #5684, #5689–#5694, #5701, #5702. Earlier leftovers: #5370, #5403, #5406, #5407.
- **Gates.** `9896b1cf7` re-zeroed clippy `-D warnings` on 10-12. Two production lock nests behind #5734 came out: `DialogueQuestConditions` is released before a quest-level gate is evaluated (`8e4c6e40a`), and the Story Manager walk no longer nests `QuestStageState` reads (`35f1cf051`). A local lane run at close passed 9848 tests with no cycle. Clippy was red again by close.
- **Interpreter cost and the bench of record.** The interpreter's four systems all run exclusive in `Update`, so the session closed by measuring them. Real cells are cheap: about 70 µs a frame on Bleak Falls Barrow, single digits on the Bannered Mare, and a scripted-scene A/B adds 0.16 ms (+1.0%). The synthetic census found three unbounded paths: `script_update_system` rebuilds a map of every attached reference script each frame (~0.31 µs each), one runaway handler costs 13.7 ms against the per-run 100 000-statement cap, and an `OnCellLoad` burst costs ~1.8 µs per reference. All three are open, with no per-frame budget (`docs/audits/BENCH_vm-cost_a3a7a43b0.txt`). The bench of record was re-run at `a3a7a43b0` with an interleaved same-machine control of `a37fcba3c`. 75 runs per build, zero rejections, Cornell (the one content-identical scene) 4.9% faster on TAA. The record cannot see the interpreter, because no bench scene mounts a scripts archive.
- **Closeout.** 131 issues closed in the window. 90 had no closing-keyword commit in range: 52 carry close comments and the other 38 were closed by `Fix #N` commits that predate the window, so no archaeology was missing. The orphan audit named one candidate, #5502 (CDB `ObjectInfo.Parent` inheritance), a tracker that stays open. Clippy is red on the 1.96.0 form at `crates/core/src/character/leveling.rs:180` plus 7 lints in `crates/scripting`, and the `byroredux` bin is not reached behind them. 

Net: tests 9724 → 9955 (+231; 311 ignored), Rust LOC non-test 725 871 → 756 381 (+30 510), total 778 307 → 809 426 (+31 119), files 1244 → 1288, issue dirs 5720 → 5724.

---

## Session 98 — "Looper": five deep audits on 10-11 and a 29-audit comprehensive suite on 10-12 feed a 192-issue fix wave, #5535 turns the ABBA lane green, and #5734 turns it red again the same afternoon  (2026-10-11 → 2026-10-12, `c43c2562..bc29e892`, 195 commits)

Session 97 closed with the ABBA lock-order lane red (#5535), #5369's shadow speckle tail reopened, #5502's CDB inheritance gap open, and the 10-09 streaming-deep suite's MEDIUM/LOW tail queued. This session drained that tail (26 of #5490–#5535 closed) and then ran a loop: audit, publish, fix. Five deep audits on 10-11 (physics, renderer, NIFAL, tech-debt, scripting) published #5536–#5647, and 82 of those were fixed within the window. The 10-12 tooling and UI audits added #5648–#5674, and 15 of those were fixed. A `comprehensive` suite then ran at `5d31fd637` with 29 of its 30 audits; `runtime --game all` was cut off before it wrote a report. It found about 101 findings: 0 CRITICAL, 4 HIGH, 13 MEDIUM and about 84 LOW, published as 88 issues (#5675–#5762). Its HIGH #5734 and nine other findings (#5728–#5737) were fixed before the close. 192 issues closed in all, 59 of them older backlog from the 09-29, 10-05 and 10-08 suites. Hosted CI was never green in the window. Clippy was red throughout. The ABBA lane went green at `1cb12fb3d` (#5535) and went red again at `6709eb65e`, the #5734 fix.

- **Physics (10-11 audit, all 23 of #5536–#5558 closed).** Joint limits follow the Havok convention and use soft limit springs at 30 Hz with ζ = 1, which turns the FO3 real-data ragdoll gate green (#5536, #5538, `c6327cc6b`). Oblivion LimitedHinge derives its Perp Axis from the nif.xml identity (#5537). Ragdolls request the world-default solver iterations instead of +12 (#5546). Multibody links get their damping as force and torque (#5540). NPCs measure the floor with a ray and own their vertical (#5539). The surface-material path is a u32 end to end, for Skyrim's CRC32 materials (#5542). It also resolves packed-tri-strip sub_parts (#5541) and comes from the same walk as the shape (#5550). Footstep and impact: the probe excludes the walker's own capsule (#5545); crossings from a rolled-back substep are discarded (#5554); footsteps select from a snapshot under declared reads (#5556); plus #5549 and #5552. Water: buoyancy lift is re-derived every fixed tick with heave damping (#5547, #5618), a sleeping float wakes for waves (#5561), splashes land on the published waterline (#5562), and `water_damage_system` is the only owner of hazard damage (#5548). rapier 0.36's zero-motion depenetration and the walking grounded OR are pinned (#5559, #5560). Also #5543, #5544, #5551, #5553, #5555, #5557, #5558, #5563 and #5564.
- **Renderer.** #5369 closed. Shadow-ray disk samples use a per-pixel R2 sequence rotated by a blue IGN mask (`4d991bad7`). The parked shadow-ratio tail deepens to cap 1024 and floor 0.002 (`48bed0504`). On the Cornell penumbra, RMSE against an 8-ray reference falls from about 8.1 to 4.4 at 1500 frames. `Camera::view_matrix` builds the view from the look direction, not from a focal point at world magnitude (#5566). The transmission skip walk runs the glass leg of the remaining segment (#5565), and the foreign-hit leg gets the full visibility mask (#5455). The shadow toe stays positive above contrast 1.556 (#5506). The ReSTIR EMA caps, compute workgroup widths and SH counts come from named or generated constants (#5617, #5620). Also #5532 and #5567–#5570.
- **NIF, NIFAL and Starfield materials.** B-spline sampling maps over the interpolator's own span (#5572). Only a finite, forward span may clamp it (#5575). Colour keys are sanity-gated (#5576), and degraded channels are counted (#5577). `NiPathInterpolator` composes its percent curve with the path spline (#5571). The CDB index resolves `ObjectInfo.Parent` inheritance (`5c14ebdf8`, refs #5502). That moves IsGlass from 4 to 217 and emissive Enabled from 0 to 619 over 10,152 referenced materials. The alpha test then requires an authored `HasOpacity = true` (#5661, `0d698d16c`), and `EmissiveSettingsComponent` is parked rather than forwarded raw (#5503). #5502 stays open for the coverage signal. CDB indexes build on a background thread (#5291). Provider rebuilds share archive handles (#5288). Also #5284, #5285, #5573, #5574, #5578 and #5579.
- **Scripting, dialogue and the Story Manager.** The ObScript VM resolves references against the interleaved SCRO+SCRV list (#5629, #5630). It runs `If` on an explicit cursor stack (#5635) and bounds argument decode by the argument region (#5655). Provider lowering counts elseif depth and caps `Utility.Wait` (#5656, #5657). The fragment lowerer declines control flow and bindings it cannot model (#5631, #5632, #5638), as does a named call argument (#5068). `GetQuestRunning` reads stopped, completed and failed quests as not running (#5636). The CTDA remap covers three more functions (#5637). Story Manager: the walk no longer holds the RNG guard across `evaluate` (#5628); a node consumes the event only when it fires a quest, and every sibling-group member is placed (#5404, #5405). Every live death producer raises KILL (#5434), and every load resets the CLOC cursor (#5435). Dialogue: Skyrim Say Once is honoured per actor (#5300); a topic change cuts the voice line (#5432); the FO3 profile ships its sound and voice archives (#5433); and quest-level QUST conditions now gate their INFOs (#5734, the suite's HIGH). Also #5065 (tracked deferral), #5428–#5431, #5639, #5640 and #5648–#5654.
- **Gameplay, ESM and world.** Mid-life gear imports honour unequips and survive a failed import (#5031). Skyrim ARMA female wearers fall back to the male model (#5510). force_greet chases the PKCU template (#5511). PKDD and the legacy Oblivion PKDT/PTDT decode correctly (#5492, #5504). Non-auto-calc FO3/FNV NPCs seed their authored SPECIAL (#5338), and the HUD and SDK readers compose the `set_override` layer (#5508). Streaming: the session-replace purge releases the pending convoy's subtree (#5490), shutdown cancels the queued backlog (#5491), and stale payloads salvage their imports (#5512). Distant water is holed by the resident set, not by a radius (#5334). Ground-cover selection weighs climate × density with one union accept rate (`1505b4404`, #4906 follow-up). FO76 LSCR decodes on the modern arm (#5345), and the Starfield lighting tail has one decoder (#5346). Also #5287, #5289, #5312, #5340, #5344, #5354, #5447–#5458, #5513–#5529 and #5580–#5584.
- **Parsers, UI and tooling.** `MenuRenderer` holds decoded menu textures to a 1 GiB budget (#5658). The HKX spline gate accepts Havok's 4-byte-padded mask table (#5659). A NaN prop-bone channel drops only its own track (#5662). Empty compressed BSA placeholders extract as empty files again (#5660, #5073). The DDS header read errors instead of panicking (#5596). A test pins the debug listener to loopback (#5149). A `workspace_hygiene_tests` case now enforces the ROADMAP ≤ 800 ceiling on every commit (#5332). Doc and skill rot: #5599–#5605 and #5728–#5737.
- **Closeout.** All six closures without a closing keyword already carried landing-commit comments. Of the nine orphan candidates, #5661 had been fixed keyword-less by `0d698d16c` and was closed at this close. The other eight are trackers or forward references. #5032 stays open because its two named tests still hold their guards; the ABBA lane passes regardless. CI is red at HEAD on two jobs. Clippy has five lints, in `physics/world/mod.rs`, `texture_registry/dynamic_rgba.rs` and `vulkan/reflect.rs`. The ABBA lane fails on a new `QuestStageState`↔`DialogueQuestConditions` production nest from #5734. Both are recorded as Known Issues. The 10-12 suite's unfiled regressions are still awaiting a reopen-or-file decision. They include EXT-D6-01, a HIGH regression of #2586: the Tamriel baked-LOD lattice origin hits 0 of 36,864 `.btr` files.

Net: tests 9522 → 9724 (+202; 299 ignored), Rust LOC non-test 714 182 → 725 871 (+11 689), total 765 573 → 778 307 (+12 734), 192 issues closed, issue dirs 5487 → 5720; no bench re-run (R6a-stale-28).

## Session 97 — "Upgrade": a 17-audit streaming-deep suite gets six of its seven HIGHs fixed the next day, the 10-08 suite's tail drains, and a ten-crate dependency refresh lands rapier 0.36, whose BVH broad phase removes a whole panic class  (2026-10-09 → 2026-10-10, `f1141aeb..455b473a`, 134 commits)

Session 96 closed with the 10-08 comprehensive suite's MEDIUM/LOW batch still queued, #5352 (a ragdoll recovery substep that skipped the velocity clamp) as the oldest open HIGH, and two user-reported renderer noise defects (#5369, #5370). This session drained that tail on 10-09. The user also reported Skyrim exteriors rendering as a black void under a blown-out sky (#5482). A `streaming-deep` audit suite then ran at `3bcf6c8e8` and completed all 17 of its audits: 53 findings, 0 CRITICAL and 7 HIGH, published as #5483–#5534. Six of the seven HIGHs were fixed on 10-10. One of them (#5488) was fixed by the 2026-10 dependency refresh, which landed the same day (`317d4b7a9`..`52de1bc0a`). A same-day follow-up plan worked through what the new crate versions made fixable, and it ended with the engine's first contact events. 96 issues closed after the Session 96 close. Hosted CI was red for the whole window: first the main test job (a launcher supervision test, then accumulated clippy lints), and from the `7ef007898` push on, the ABBA lock-order lane, which is still red at HEAD.

- **10-09 suite HIGHs.** The persistent-CELL apply job no longer stamps the camera, the player capsule and body, and the foreground cell as owned by the persistent CELL (#5483). FO4's precombine de-dup gate had XCRI/XPRI inverted: every baked STAT/SCOL drew twice and the unbaked statics vanished (#5484). All five NIF scene-graph walkers get a revisit guard, after a self-referencing `NiNode` regressed #1269 (#5485). B-spline resampling is bounded by sequence span and an aggregate budget (#5486). Oblivion gets its own NPC body table and race body skins instead of FO3/FNV paths (#5487). Rapier 0.36 fixed #5488 (below). Still open: #5489, Starfield pack-in REFRs that spawn nothing because template-CELL instancing is not implemented. MEDIUM follow-through: creatures no longer run the humanoid seating path, which had frozen 59 FNV creature placements inside furniture (#5495). Seated NPCs restore through the seating write path (#5501). Eat/Sleep resolves linked-ref and In-Cell anchors (#5500). FO4 `TPTA` per-flag template actors are decoded (#5498). The LOD rings key on WRLD `PNAM` "Use LOD Data" (#5496). The MSWP Color Remapping Index is applied as the palette row (#5497). Also #5493, #5494, #5499, #5507 and #5531.
- **10-08 and 10-05 suite tails.** Story Manager `SNAM` is walked as the previous sibling (#5385), the open item Session 96 named. Event fills are saved as reference FormIds (#5394), and `FromEvent` fills probe liveness (#5419). Dialogue: voice resolves through the owning plugin and the authored name rule (#5393, #5395) on a byte-budgeted LRU (#5382); force-greet holds for a dead player or an open conversation (#5392); Random INFOs follow the authored positional stack (#5397). Cinematic re-adoption resolves cells from roots (#5384). Eat/Sleep anchors on the authored PLDT location (#5391), and on FO3/FNV the sit fallback is documented as the legacy sleep path (#5390). Records: NPC_ `WNAM` skins (#5359), Skyrim `BODT` (#5358), RNAM at xEdit's 1/24 scale (#5386), Starfield `WTHS` schema decode (#5364) and Oblivion child climate inheritance (#5388). Also menuxml 16-bpp DDS and include budgets (#5399, #5400), bone-index bounds (#5389), the loose `.mat` layout (#5396), Papyrus CK flags (#5398), and the 10-05 tail: #5170/#5171, #5210, #5211, #5273, and #5274–#5283 (CDB blend state and emissive capture, #5277/#5283).
- **Dependency refresh (2026-10-10).** glam 0.33; rapier 0.36 with parry 0.31 and nalgebra 0.35; wasmtime 49 and logos 0.16; kira 0.12 with an explicit feature set; egui 0.36, egui-ash-renderer 0.13, rfd 0.17 and image 0.25; Ruffle nightly-2026-10-10 with wgpu 30; plus toml, lz4_flex, string-interner, sysinfo, nvml-wrapper and tracing-tracy. wasmtime 49 raises the bin crate's MSRV to 1.96. The follow-up plan ([`dependency-update-followups-plan.md`](docs/engine/dependency-update-followups-plan.md)) ran in four waves. Wave 1 was code fixes: Havok-style geometric-mean contact combining (`04cb6333d`, so a restitution-0 body no longer bounces off a bouncy floor), a pin on rapier 0.36's at-rest grounded verdict (`738ab7391`), wasmtime fuel regression tests, and trimmed image codecs. Wave 2 was measurements: the FO4 grid-cross broad-phase hitch is gone, with crossing registrations peaking at 5.11 ms against the old 52–60 ms MultiSAP cost; #4772's FO3 restore explosion survives the upgrade. Wave 2 also found that egui-winit had consumed Tab on every frame since boot, so the default Tab→Inventory binding had never fired (`10cddd22e`, live-confirmed through a `/dev/uinput` keyboard). Wave 3 was cleanups. Wave 4's feature tracks are resolved: zero-copy Scaleform stood down, cloth blocked on `BSClothExtraData`, the collider view assessed and parked.
- **Physics.** #5352 (HIGH, `1efdfda4a`): a recovery substep now still clamps the bodies the restore did not claim. Rapier 0.27+ replaced the multi-SAP broad phase with a BVH that has no grid and skips non-finite AABBs, which removes #5488's `sap_axis.rs` panic. The P1 smoke then caught a quarantine loop, 253 restores of one Whiterun corpse in ~10 s, fixed by re-enabling a quarantined body one step later (`52de1bc0a`). Also #5353 (free ragdoll roots take body speed caps), #5355/#5356, #4134 and #5531. Wave 4's footstep/impact track landed in full. The Havok surface material is carried from the bhk tree into each collider's user-data (`886edcded`, `441d90c2f`). Footsteps select a sound per material, and clutter impacts play from `ContactForceEvent::started` crossings (`1291f370a`), the first contact events the engine has ever run. Both maps ship empty until IPDS/IPCT decode lands, so production behaviour is unchanged.
- **Renderer.** #5482: the cinematic contrast pivoted pre-exposure radiance at 0.18 and floored everything under 0.0415 to zero. It now grades exposed radiance with a shadow toe (`3bcf6c8e8`). #5369 is partly fixed (`2a7223121`). All three EMA causes the diagnosis found are fixed: an intensity-blind light-rig key now drives the history mode, so light flicker no longer resets the shadow-ratio EMA (#5507 makes the key independent of light order); a hard history clamp no longer defeats the cap; and the parked tail is deeper. What remains is the one-shadow-ray-per-pixel speckle tail. Also SVGF's nearest-tap fallback (#5211), DDS luminance formats for Oblivion glow maps (#5402), ash's bounded name accessors (#5273), and #5157, the long-standing FNV hair that floated in front of the face.
- **Tooling and hygiene.** The skill validator checks git-log pathspec tokens (#5473). The workspace clippy gate is green again, with the `--all-targets` bucket cleared (#5477, #5474), and every CI rust-toolchain step names the pinned toolchain (#5478). Also #5470–#5472, #5475, #5476 and #5479. `/audit-sync` re-synced the skills over `287214103..52de1bc0a` (`ecd30d6d9`).
- **Closeout.** All 31 in-window closures without a closing-keyword commit already carried landing-commit comments. #3398's one orphan reference is descriptive; that issue stays open by design. Two "partial"/tracker commits had auto-closed #5369 (`Fix #5369 (partial)`) and #5170 (made the tracker by `2dab4ff48`), while the code still cites both as open trackers. Both were reopened. The ABBA lane's four lock-order cycles were untracked and are filed as #5535. The skill validator's 8 stale paths were all upstream-crate cites in the dependency plan; they are now italicised. The MSRV notes in CLAUDE.md, `contributing.md` and the p6 smoke now say 1.96.

Net: tests +127 (9395 → 9522, 0 failing; 289 ignored); Rust LOC +10 069 src / +10 524 total (714 182 / 765 573); source files +2 total / +2 outside `tests/` (1235 → 1237 / 1144 → 1146); workspace members 34 (unchanged); open issue dirs +68 (5419 → 5487); open GitHub issues 200 → 164 (3 HIGH: #5369, #5370, #5489). Bench: not refreshed. The record at `a37fcba3c` is now 616 commits behind (R6a-stale-27).

## Session 96 — "The Conversation": the Story Manager and dialogue trees go live, NPCs learn to eat and sleep, and a 30-audit suite fixes all 11 of its HIGHs the same day  (2026-10-06 → 2026-10-09, `588a3773..5b455ce1`, 89 commits)

Session 95 closed with the 10-05 suite's MEDIUM/LOW tail still queued and #5352 as the only open HIGH. This session drained that tail on 10-06/07. It then built three gameplay layers that had been blocked or unscoped: the Skyrim+ Story Manager (#5366 Phases 0–4), dialogue trees (#5367: greeting, line lifetime, force-greet, FO3/FNV voice, and the Skyrim ForceGreet dialect), and the M42 Eat/Sleep procedures (`00f580e09`). Because so much new gameplay code landed at once, a `comprehensive` suite ran on 10-08 at `00f580e09`. 29 of its 30 audits completed (runtime was stopped mid-bisect), and they found 114 distinct findings, 11 of them HIGH. Most HIGHs were in the new code. All 11 were fixed that evening, and the MEDIUM/LOW batch followed on 10-09. The user also reported two renderer noise defects, filed as #5369/#5370. 119 issues closed in the window.

- **Story Manager (#5366).** Phases 0–1 (`3ba9f1d5c`, `b7bc1a8a4`): `SMBN`/`SMEN`/`SMQN` decode, `KILL`/`CLOC` producers, and condition-gated dispatch into the canonical quest lifecycle, gated live by `sm1-story-manager.sh`. Phase 2 (`17fed2565`): event-data conditions and `FromEvent` alias fill. Phase 3 (`26b6a779c`): `DNAM` node policies and save-persistent node state. Phase 4 (`006905d74`): the FO4/SF dialect and the `AHEL` producer. The suite's findings against it: nodes no longer pass on uncatalogued condition functions (#5380), the hello-location read moved out from under the `StoryEvent` guard (#5372, which also fixed #5066), and the Update ordering contracts are pinned (#5415). Still open from the suite: `SNAM` is "Previous Node" in xEdit and CommonLibSSE-NG, but it is walked forward.
- **Dialogue trees (#5367).** Phases G/L/F (`14cff35ae`): the greeting layer, Random/SayOnce/Goodbye line lifetime, and force-greet. Phase V (`f8950e7cc`): per-line voice on FO3/FNV. Plus the Skyrim ForceGreet procedure-tree dialect (`287214103`) and the `dt1`/`dt2` gates. The suite's fixes: ambient force-greets now install only from modeled, player-targeted Conversations, which stops 60 FNV and ~60 FO3 NPCs force-greeting forever (#5376); DIAL overrides fold INFO children instead of replacing the master's topic, which had cost each FNV DLC ~9k master lines (#5375); every dialogue-page leave path runs the teardown (#5409); and voice lines are entity-anchored and stoppable (#5410). FO3/FNV dialogue honours each INFO's own owning quest (#5271).
- **AI packages and actors.** Eat/Sleep behaviour components (`00f580e09`). Their walk step now goes through `Transform`, with the physics guard scoped to the step (#5373, #5371). The cinematic retention from #3817 is reversible (`63bf3347f`), and its re-adoption no longer cell-owns the player, which had despawned it on the next unload (#5379). A player `SetBase` gets its own layer, out of the constant-spell sum (#5412). The player gets `RaceSpells` beside its `SpellList` (#5413). Entity-backed sound emitters follow their source (#3086).
- **Renderer and parsers.** `parse_dds` honours 32-bpp channel masks (#5378; Skyrim SE terrain LOD had R and B swapped). The menuxml decoder survives zero or narrow masks (#5377). Starfield CDB height maps no longer arm parallax occlusion (#5381). Transmission lobes take their own shadow trace (#5249). #5368 fixed that commit's uncompilable shader and its stale `.spv` pair. TLAS scratch peak tracking (#5250) and the one-time-helper wait-failure arm (#5270). Oblivion child worldspaces inherit their parent's water and climate (#5374). The Fallout-legacy LOD rings select from an authored-quad index (#5222).
- **10-05 suite tail and infrastructure.** Single source-scan cut in core (#5100), the `SHADER_DEFINES` table (#5097), the save gate and registry guard (#5253, #5255, #5247), corpse handling (#5248, #5267), gear reconcile (#5266, #5268), the CI RT lane keeps RT alive and asserts it (#5261, #5263, #5416), NIF harness strictness (#5232, #5258–#5260), and the FNV gate re-pins (#5256, #5257). Clippy `--all-targets` is clean again, with the scratch `cond_dump` example removed (`c5113f0d9`, `97b0b244f`).
- **Open from the user, not the suite.** #5369: stochastic direct-light shadows never converge, reproducible in the Cornell box. #5370: dense speckle across the FO4 Institute. The stopped runtime audit's golden-frame bisect puts the first appearance of the grainy penumbra at `186234944` (ReSTIR light identity, 09-26); that is a lead, not a cause.
- **Closeout.** The 49 in-window closures with no closing-keyword commit all already carried landing-commit comments. #5066 was fixed by `1c15a2270` without a keyword; it is now closed with a comment. Hosted CI is green at `14b0d33f2`, so the three-job red Known Issue from Session 95 is retired.

Net: tests +102 (9293 → 9395, 0 failing; 282 ignored); Rust LOC +10 146 src / +10 961 total (704 113 / 755 049); source files +9 total / +9 outside `tests/` (1226 → 1235 / 1135 → 1144); workspace members 34 (unchanged); open issue dirs +120 (5299 → 5419); open GitHub issues 159 → 200 (3 HIGH: #5352, #5369, #5370). Bench: not refreshed. The record at `a37fcba3c` is now 481 commits behind (R6a-stale-26).

## Session 95 — "Before Sunset": a 27-audit suite feeds the fix wave, the Skyrim melee gate goes green, and every game's golden hour gets its sun back  (2026-10-04 → 2026-10-06, `876ad2ae..eb479269`, 133 commits)

Session 94 ended with #5161 blocking the Skyrim P2 gate, #5238 (FO3/FNV NPC Health seeded from the player curve) as the only open HIGH, and the 10-03 renderer audit's doc-rot tail still queued. This session cleared those first. On 10-05 it ran a 27-report audit suite, re-synced through the new `/audit-sync` skill (`a2c24b16e`), which filed #5244–#5364 (121 issues, 4 HIGH; 33 closed by the close). Then it fixed three of the four HIGHs and much of the suite's MEDIUM tier. Live checks of the sky turned up a defect common to every game: each one rendered its golden hour as a slate-grey dusk. Fixing that became the session's second thread. 187 issues closed in the window. #5352 is the only open HIGH.

- **Physics and the playable slice.** #5161 (`5ae7f8ad4`) contains the ragdoll solver explosion before it reaches rapier's multi-SAP broad phase. With it, Skyrim `p2-melee-core.sh` passes end to end. #5246 closed the follow-on FNV panic: NaN velocities slipped past the clamp, and bodies that explode repeatedly are now detached from their articulation. Release victims are detached from surviving parents before `despawn_batch` (#5310), and `physics/src/world.rs` is split into `world/{mod,queries,recovery}.rs` (#5311). #5352 (HIGH, open) is a recovery substep that skips the velocity clamp.
- **Actors and character.** FO3/FNV NPC Health now comes from the authored NPC curve, DATA Base Health plus the masters' NPC multipliers, instead of the player curve (#5238; Three Dog had spawned at 180 against an in-game 25). The P2 fixtures were re-pinned to match. FO3's dismember-trigger corpse idiom is recognised at load (#5223, ~85 placements), and #5304 restricts that to exact vanilla EDIDs from vanilla masters. On a pre-baked FaceGen miss, the Skyrim player's head is now assembled from its PNAM head parts instead of spawning headless (#5095). Footsteps follow the player body and are gated to grounded land motion (#5146, #5305), and actor-state script calls decline on the player (#5298).
- **Sky, weather and water.** The TOD palette now holds SUNSET through the sun's whole descent (`56786698b`). Before, it was 67–69% night by golden hour. The sun disc's luminance is floored against the sky behind it, so Skyrim's dim sun stays visible (`c60405083`). Oblivion's climate now resolves through the region chain and the CS naming convention, since Tamriel's WRLD authors none (`b4497ec1d`). Starfield's WTHS-only climates get an authored weather (#5363), and `light.dump` reports cloud coverage and the live grade. #5362 (FO4's identity grade) was closed after a byte check showed the grade is authored that way. Water: the distant-water hole now matches the streaming boundary exactly (#5244), flowing water moves with its current instead of the wind (#5245, #4929), and water eases through cross-climate fades (#5179). Also #5173, #5178, #5180, #5183 and #5184.
- **Renderer.** The rest of the 10-03 audit: transmission lobes are split out of traced shadow visibility (#5192). Also non-finite TLAS integrity (#5200), BLAS in-flight unwinding (#5201), the light↔identity sort (#5204), sampler leaks (#5207) and teardown lock poisoning (#5209). Doc rot: #5172, #5202, #5203, #5205, #5208, and #5212–#5221.
- **Parsers, scripting and UI.** Starfield's `hudmenu.swf` parses through a PlaceObject3 dialect shim (#4470), and the RACE `SPLO` racial spell pair lowers onto the player (#4415). The loose `.mat` resolver from #762's Stage A is built (#4277); vanilla ships no loose `.mat`. ESM: INFO DATA typing (#4469, #5295), the DIAL Top-level flag (#5224), TRNS Around Origin's real bit (#5296), and Starfield XRGD positions in engine units (#5299). Non-FormID values are kept out of the remap (#5075, #5076), and the CELL walkers are deduped (#5309). BSGeometry skin indices are bounded (#4268). Papyrus statement termination is enforced (#5322). The fragment journal and queues are fixed (#5297, #5307), along with the HUD catalogs (#4720–#4725). The CDB fails loudly instead of degrading silently (#5319, #5320, #5323).
- **Tooling and infrastructure.** `rust-toolchain.toml` pins rustc 1.96.0 (#5308). Other fixes: strict launcher profiles (#5294), a debug drain that stays alive under the pause menu (#5141, #5292), `light_count_spot` in the telemetry schema (#5132), and file splits for streaming, actor records and volumetrics (#5092, #5093, #5094). The parse-rate records were refreshed (#5080, #5098).
- **Closeout.** It fixed four defects found at the close:
  - A parallel-runner race, latent since #5197's second fixture, in which two Starfield `.mat` fixtures shared one global CDB-index cache key. It made the full suite 9292/1.
  - Five pinned-1.96 clippy lints in this session's code, in plugin, ui and scripting tests.
  - The Miri CI job, red since #5308's pin overrode its nightly; it now runs `cargo +nightly miri`.
  - 16 audit-skill paths left stale by the streaming and physics splits.

  The 9 Session 94 closures that lacked an in-range citation now carry landing-commit comments. #5076 was fixed by `9b099b31f`, but its bare sibling ref left it open, so it was closed here.

Net: tests +121 (9172 → 9293, 0 failing after the closeout fix; 265 ignored); Rust LOC +9 664 src / +10 090 total (693 967 / 744 088); source files +19 total / +18 outside `tests/` (1207 → 1226 / 1117 → 1135); workspace members 34 (unchanged); open issue dirs +130 (5169 → 5299); open GitHub issues 175 → 159 (1 HIGH, #5352). Bench: not refreshed. The record at `a37fcba3c` is now 390 commits behind (R6a-stale-25).

## Session 94 — "The Magnificent Seven": seven new audits feed a 130-issue fix wave, the P2 gates go green on FNV/FO3, and distant water drops its phantom sheet  (2026-10-01 → 2026-10-03, `86a88325..83fbbaaa`, 74 commits)

Session 93 closed the playable vertical slice with #5156 (the FNV p2-melee-core preflight) still failing, 157 issues open and the older renderer queues (09-23, 09-26) not yet drained. This session drained those queues first, then ran seven new audits: tooling and exterior on 10-02, then renderer, FO3, FO4, runtime and character on 10-03, which filed #5162–#5242. All of the tooling findings, and part of the renderer and FO4 findings, were fixed the day they were filed. 130 issues closed in the window. The character audit filed the only open HIGH, #5238: FO3/FNV NPC Health is seeded from the player curve.

- **Playable slice follow-ons.** `273692be5` records the P2 gates of record: FNV and FO3 are green at HEAD and #5156 is closed. The FNV fixture moved off the Initially-Disabled GSTrudy to GSSettlerCM (`7d99ba7f0`), and the FO3 fixture's frozen-reference pin now uses the engine's 6-digit FormID padding (`aabe0e053`). Skyrim is blocked on #5161, the rapier multi-SAP panic. `44f7bab55` hardens against it (it refuses insane keyframe targets and logs invalid-solve evidence) but does not fix it. Melee swings resolve through a swept corridor instead of a zero-width ray (#5160). `e60911864` adds the Creation-era LSCR model loading cover for Skyrim (inline SNAM/RNAM/XNAM pose) and FO4 (TNAM→TRNS), with the `p6-loading-model.sh` smoke. The FO4 audit then found TRNS rotation is radians, not degrees (#5229, `f3e1bba62`).
- **Renderer.** The 10-03 audit filed #5187–#5221 (report `3cf32ee5a`), and 12 of those 35 issues are closed. Skin compute is gated on geometry residency, and the descriptor gates close when the geometry globals die (#5187, #5188). The geometric-horizon clamp that #5018's ray origin dropped is restored (#5191). AS scratch is sized for max(build, update) (#5195), and the #679 skinned forced rebuild is swap-on-success (#5194). Oblivion's `__MAX_Default_Light` exporter artifact no longer spawns as a scene light (#5189). CDB material translation is honest about scalars, per-slot replacements and flags (#5190, #5196, #5197, `978d25c19`). Also: `ExposureTuning` defaults come from the renderer's constants (#5198), and `perturbNormalGrad`'s tangent lengths are guarded (#5199). From the older queues: BLAS scratch, fallback descriptors, transactional descriptor recreation and cubemap DDS validation (#4884–#4887); non-finite transform and TLAS guards (#4633, #4782); allocator-lock poison recovery (#4599); instance and UI-overlay capacity clamps (#4722, #4726); volumetrics history and combustion fixes (#4774, #4778, #4780); CPU-side light identities with a coarse transport-occupancy mask (#5055, #4784); and early fragment tests for lighting-shader kinds 1–16 (#5057). `7d99ba7f0` retunes interior exposure (an `INTERIOR_AMBIENT_SCALE` and a meter envelope) for #5158, which stays open until it is checked by eye.
- **Exterior and water.** Distant LOD water is now one quad per cell at that cell's effective XCLW height, instead of one worldspace-default sheet (#5243, WATAL W2-01). That removes the phantom ocean over FNV's dry basins and puts distant Lake Mead at its own height. From the 10-02 exterior audit: the ground-cover model tier thins over-budget chunks farthest first, couples tile-less cells to their BTXT base, and keys its records on an exact placeable bitset (#5174–#5176). FO76 WATR absorption is lifted per metre (#5169). FO4 exterior precombines were placed at about 2× world position; they now place at a zero origin (#5228, #5233).
- **Gameplay and character.** Restoring a save reconciles the player's faction ranks and worn gear (#5058, #5034). Gear leaving the inventory mid-life is released (#5028). Player templates read through their TPLT terminals (#5047), and `interaction_system` declares its Npc reads (#5035). Doc corrections: #5044, #5048, #5051.
- **Tooling.** Fixes from the 10-02 tooling audit: the launcher saves only the settings it changed (#5162); `atomic_write` cleans up its temps, and the #5143 guards now actually fail when they should (#5163, #5164); debug cell-load paths are confined to the startup roots (#5165); `profiles.toml` edits touch only `[roots]` (#5166); `byro-detect` rejects unknown flags (#5167); and console line continuations are restored (#5168). Also: a non-chosen upscaler fallback is never persisted (#5030), the dhat heap-bounds binary runs as a sequential harness (#5050), and the NIF-side fixes #4628–#4631, #4634, #4710 and #4719.
- **Closeout.** It fixed two regressions this session had introduced. `98061ec58` (#5243) broke the boundary-material spawner guard: the rebuild's mesh swap on the existing LOD-water entity is now an exemption, recorded by entity name. `7d99ba7f0` retargeted the FNV fixture without updating `check-playable-smoke-contracts.sh`, so that CI job had been red since 10-02. All 73 closed issues with no closing-keyword commit already had close comments naming their landing commit. Of the five orphan candidates (#3398, #4906, #5158, #5161, #5192), none can be closed.

Net: tests +91 (9081 → 9172, 0 failing after the closeout fix; 261 ignored); Rust LOC +6 871 src / +7 260 total (684 303 / 733 998); source files +3 total / +3 outside `tests/` (1204 → 1207 / 1114 → 1117); workspace members 34 (unchanged); open issue dirs +86 (5083 → 5169); open GitHub issues 157 → 175 (1 HIGH). Bench: not refreshed. The record at `a37fcba3c` is now 255 commits behind (R6a-stale-24).

---

## Session 93 — "The Return of the King": the playable vertical slice closes on an 82-cycle F5 → door → F9 soak, and a 30-audit suite feeds a 209-issue fix wave  (2026-09-29 → 2026-10-01, `8b334c10..0f914283`, 159 commits)

Session 92 left the playable vertical slice at P4 (no dialogue) and P5 (no persistence gates), with 163 issues open and six of them HIGH. This session ran both tracks together. On the slice, it built NPC dialogue end to end, closed P4 on 2026-09-30, then landed F5/F9 quicksave and quickload and the P5 hardening smokes. On the backlog, it ran the full comprehensive audit suite on 2026-09-29: 30 of 30 audits at `9fcfdc3fc`, with 0 CRITICAL, 14 HIGH, 46 MEDIUM and 100 LOW findings. It then fixed those findings together with the unfinished renderer (09-24/09-26) and exterior (09-27) audit queues. 209 issues closed in the window, and no HIGH issue is open at close.

- **Playable vertical slice: P3 → P5 closed.** P3: the player body gained a third-person walk/idle animation (`db8351587`), and equipped items import their worn mesh mid-life (`0182fc5e8`). P4: NPC activation leads to topic selection (`ab31cfefe`). A native response surface backed by Skyrim DIAL QNAM quest ownership (`766e1746e`) presents the line. DIAL categories and DLBR branches decode (#5045, #5037). Dialogue gating keys on the selected NPC (#5038, #5043). The spoken line's `TIF_` INFO fragments dispatch, and objective transitions announce (#5152, #5153, `c59600138`). P5: F5/F9 go through the canonical save queue, and `engine.quit` was added (`bae84e54b`). The F5/F9, quest, door-transition and soak smokes landed in `ae8ead741`, with failure diagnostics in `8e91ded3b` and `2fb4c5f2f`. `43fb759a6` records the gates of record, including a soak PASS over 82 cycles. Two defects are left open as follow-ons, not blockers: #5155 (an intermittent restore defect in the soak) and #5156 (the p2-melee-core FNV preflight, which already failed before this session).
- **Gameplay and death state.** FO3/FNV corpses now key on the base actor's DATA health (#5005). Oblivion's Starts Dead base flag 0x80000 is decoded (#5013). FO4 "Starts Unconscious" actors spawn dormant and `SetUnconscious` is modeled (#5017, on top of the XRGD pose decode `260afc33f`, which nothing consumes yet). Derived AVs compose with their modifiers, and the player's pools stay current (#5039, #5042). `GetIsID` compares the base object (#5041). A saved absence clears Dead and restraint (#5027, #5052). Hysteresis-band refs park their state (#5054). A scripted StartCombat takes over an ambient fight (#5046). Combat feedback no longer depends on the AI kill switch (#4709). Third-person gameplay rays start at the eye (#5124).
- **Starfield.** CDB Phase 2 got a streaming `MaterialIndex`: 500 403 keyed objects from the 105 MB vanilla CDB in ~2 s at ~470 MB peak, against 9.19 GB for the generic parse. The same commit fixes the XMCOLOR R↔B transposition (`224a19372`). `18fce7e43` wires the index into `merge_external_material`, so `.mat` texture slots now merge. #3398 stays open until its definition of done is checked. WTHR fog, the FNAM tail, the 108-byte LGTM DATA and WATR DNAM now lift to engine units at the parse boundary (#5134, #5001, #5002, #5151).
- **Renderer.** From the 09-24/09-26 audit queues: DDS upload purges and the recorded-command pin (#4879, #4880); `build_blas_batched` and buffer-constructor unwinds (#4881–#4883); the old swapchain retires right after the new one exists (#4890); one failure-path policy for upload orchestrators (#4891); RT and every force-enabled feature become device-selection requirements (#4894, #4895); and an ACES zero floor (#4840). Also a doc and guard sweep (#4870–#4878, #4956–#4958, #5023). From the 09-29 suite: the direct-light visibility ray's origin faces the light (#5018), the ReSTIR reservoir clear reaches fragment reads (#5062), the caustic splat is gated per FIF (#5064), and desaturation-to-lift compensation sits between the meter and the tonemapper (#5154).
- **Exterior.** One canonical outdoor sky and sun for interiors (#4902, #4909, #4915). The ground-cover model tier's placement, budget and guards are fixed (#4919–#4923), and blades take their ground colour and affinity from the BTXT base through the shared splat chain (#4903, #4905, #4907). Skyrim's `.btt` tree-LOD family is registered (#4913). Weather now cross-fades the sun arc and owns the exterior image space (#4914, #4916, #4926, #4928). XWCU currents recompose the water scroll (#4911). NIF lamps consume the canonical LIGH falloff (#4938). #4906 (LTEX→GRAS association) is only partly done.
- **Bench and runtime.** Runtime baselines record the bench camera pose (#5125). That showed R6a-regress-22 to be mostly a bench-camera move, not a renderer regression (#5128); a small view-dependent residual stays open. The carried `entities_total` moves are now attributed in the TSVs (#5131, #5133). The bench record itself was not refreshed this session.
- **Tooling and hygiene.** The ungated `clippy --all-targets` bucket went from 824 sites to zero (#5115). The rustc 1.98 lints are fixed, and CI clippy uses `--keep-going` (#5121). Session-close budgets became measured ceilings (#5111). AGENTS.md is now a symlink to CLAUDE.md (#5107). Throwaway probes were swept (#5114). The CI shader job gained python3 (#5116), and the Vulkan lane must now prove it selected a device (#4987). Every byro-dbg harness follows the release debug-server opt-in (#5142, #4752). Durable writers no longer replace a good file with a bad one (#5143, #5144), and the launcher bounds its TES4 prefix read (#5145). Five oversized files were split (#5087–#5091), and the parser and Papyrus-lexer findings were fixed (#5006–#5008, #5016, #5019, #5021, #5084).
- **Left open at close.** 157 issues are open: 0 HIGH, 49 MEDIUM, 99 LOW. The closeout found hosted CI red on two jobs at `2fb4c5f2f`, and neither is filed yet. First, CI's current-stable clippy fires `chunks_exact_to_as_chunks` and an `f32: From<f64>` fallback that local 1.96.0 does not. Second, the Vulkan lane now reaches lavapipe, but its bare `[Vulkan]` grep fails on INFO lines. The closeout also left close comments on five closed issues that had no citing commit (#4817, #4819, #4820, #4822, #4823) and fixed six audit-skill paths that the `npc_spawn/resumable/` split had broken. Of the seven orphan candidates, only #3398 might be closable.

Net: tests +174 (8907 → 9081, 0 failing; 259 ignored); Rust LOC +15 076 src / +15 930 total (677 432 / 726 738); source files +6 total / +6 outside `tests/` (1198 → 1204 / 1108 → 1114); workspace members 34 (unchanged); open issue dirs +179 (4904 → 5083). Bench: not refreshed. The record at `a37fcba3c` is now 180 commits behind (R6a-stale-23).

---

## Session 92 — "Rush": FO4 grid crossings drop from ten seconds to under one and a half, the refreshed bench record finds a real regression, and four new audits feed the fix wave  (2026-09-27 → 2026-09-29, `e32d3511..546e7fbc`, 45 commits)

Session 91 closed with the bench record 708 commits stale, and an FO4 exterior grid crossing took about ten seconds to reach full detail. This session started on the streaming path. It landed fourteen measured commits, each with before/after figures on the FO4 Commonwealth 0,0 radius-1 grid-cross, and each took one serial or main-thread cost off the crossing. The session then refreshed the bench record with the same-machine control Session 91 asked for. The control found that FO4 frame time roughly doubled somewhere in `4c9a5b36..99933f87b`. Renderer and legacy-compat audits (09-27) and ECS and concurrency audits (09-28) filed #4938–#5000. The fix wave closed most of those, plus the unfinished exterior, gameplay, parser and NIF items from 09-21 to 09-27. 116 issues closed in the window.

- **Streaming and grid-cross performance** (FO4 Commonwealth 0,0 r1, figures from each commit's message). Full-detail readiness per crossing went from 10.4–10.7 s to 8.0–8.2 s when streamed NIFs' textures were prefetched on the stream pool (`a3632909a`). It reached 6.9–7.3 s once FO4 precombines were pre-parsed on the cell-stream worker (`e593770f0`), and 1.37–1.39 s once quest-alias candidates were indexed by the field each fill matches (`ee952b499`: alias refresh 450–760 → 16–17 ms, frame p95 ~800 → ~100 ms). Around those:
  - Archive reads: BSA, BA2 and CSG extraction now use lock-free positional reads (`1b8b21f3f`). Worker tasks extract their own inputs, and each is admitted against a 64 MiB budget using the entry's `declared_size` (`67de801f8`, `dbc1c88c2`).
  - Main-thread tails: condition-only aliases are judged once per refresh, 11.9–17.7 → 2.8–4.4 ms (`996bf7315`). Physics shapes convert on rayon: first-tick registration 871 → 86 ms (`ad1d53a11`). Fixed-on-fixed pairs stay out of Rapier's narrow phase: first step 176 → 56 ms (`fe80f4d76`). A VRAM-scaled rebuild ceiling (`5226d73e2`) and in-place CPU pool compaction (`7e9da5dcc`) remove the crossing's 210–310 ms frames.
  - Measurement fixes: the SLOW FRAME warning was blind to bench hitches, because the fixed bench step made every frame read 16.7 ms (`4dba10825`). A load order's plugins are now walked in parallel and folded in order (#3813).
- **Bench record.** `d7cd1f07f` refreshed the record at `a37fcba3c`: 75 runs with zero rejections, closing R6a-stale-22. The control rebuilt `4c9a5b36` and ran it on HEAD's harness. It found Dugout TAA at 11.17 → 24.65 ms, almost all of it fence wait, while draw batches doubled (326 → 659) on unchanged content. This is filed as R6a-regress-22; the bisect has not run yet. `69266fb82` records the measurements behind closing #4793 and #4795.
- **Renderer (09-27 audit, #4940–#4981).** In `a37fcba3c`, ReSTIR's fresh stream sums enumerated lights instead of averaging them (#4940; left open until a transport-oracle A/B runs), and its temporal accumulation uses a shadow-ratio estimator (#4942). The window-glass candidate loop now runs, and the portal sky is sampled along the view ray (#4945, #4950). The SSS lobe (#4946), `dielectricF0FromIor` (#4973) and IGN noise (#4951) are corrected. The CLI upscaler no longer gets overwritten by, or persisted into, settings (#4947, #4974, #4975). Also: temporal history resets on raw-view exit (#4966), dead skin/morph slots stay reapable (#4969), the in-place compaction and the final instance grow are pinned (#4959, #4960), and memory-budget rows are corrected (#4961–#4963). Commits: `efc059f3a`, `a37fcba3c`, `4ec1e48c5`, `21319618c`, `b978bb5a1`. 5 of the 42 are still open, and so are both legacy-compat findings (#4938, #4939).
- **Concurrency and ECS (09-28 audits, #4982–#5000).** The lock-order lane is green: both unload capture passes, and `pickup_loot` with `reference_state::restore`, took their locks in conflicting orders (#4982–#4985). egui texture transitions and retirements are fixed, and a timer query-pool leak is closed (#4986, #4988, #4998). Access declarations follow cross-file hops, and `player_body_facing_system` moves to Update (#4994, #4995). The CI step now keeps the lock-order check's real status (`tee` without pipefail hid it, #4993). The archive-read follow-ups make the "never wait" claim true on all three readers (#4999, #5000). The `vulkan-validation` lane resolves lavapipe's ICD manifest by glob; #4987 stays open until a CI run reaches a device.
- **Gameplay.** REFR/ACHR Initially Disabled and Starts Dead are decoded, so quest-gated refs no longer spawn live and authored corpses stay down (#4813, #4814, #4820; FORMAT_MAJOR 28 → 29). NPC spawn arms combat only at job finalize, and an actor's `SpellList` now persists across reloads (#4817, #4819, #4822, #4823; FORMAT_MAJOR 29 → 30). Ambient AI re-seats after a save load, and ambient combat disengages after a 10 s grace (#4815, #4816, #4821).
- **Player body and presentation.** `a070baaad` gives the player a visual body, assembled through the NPC spawn machinery: race skeleton plus outfit meshes, parented under the capsule. It adds `PlayerCameraView` (V / `player.view`), a third-person boom, the `player.body` command and a `p3-player-body.sh` smoke. The same commit, though its message does not say so, makes auto-exposure the boot default (`--no-auto-exposure` opts out) and lowers base fog strength to 0.8. It left `RendererConfig::default()` out of step with the CLI default and turned one test red; this closeout fixes that (`546e7fbc`).
- **Parsers, NIF, tooling.** Parser follow-ups from the 09-21 audit: the BA2 DX10 header size multiply, the sfmaterial readers, and extract errors that were swallowed are fixed. A `parsers` real-data CI job was added (#4656–#4663). NIF follow-ups: the real-data-gates workflow now parses (#4619), and Havok constraint-stub detection is fixed (#4626, #4627). Seven more parser sites no longer glue the next line on (#4763). texture-upscale output collisions and per-set failures are fixed (#4761, #4762), and `--rotation-mode` passes through unclamped (#4764, #4126). `cargo clippy --workspace -- -D warnings` is green again (#4765).
- **Closeout: ROADMAP restructured.** ROADMAP had grown to 1 771 lines (323 KB) of accreted history: seven superseded bench records, 58 closed Known Issues, per-milestone implementation logs of up to 15 KB a row, and Status paragraphs dated 2026-05. It is now 759 lines of live state. Status is current; the tier tables hold open rows only; Completed Milestones gained the ~25 closures it was missing; Known Issues is open-only and re-verified; and census numbers live only in Project Stats. Everything retired moved verbatim to `docs/archive/roadmap-history.md`. Re-checking the open items dropped several that were already fixed (#3306, #1451, the parry3d nested-compound panic via #373, R5) and removed timing figures that had no repro command. The same close fixed six audit skills whose symbols had been renamed in code (GpuLight 80 B, the exposure fallback, the Skyrim env var).
- **Left open at close.** Six issues are open at HIGH: #4940, #4879, #4880, #4752, #4750, #4749. All 19 findings from the 09-26 renderer audit (#4879–#4897) are still open, and 28 of the 40 exterior findings. 163 issues are open in total. Every one of the 24 issues that closed without a citing commit in range already has a close comment naming its commit. The three orphan candidates (#4415, #4940, #4987) are open on purpose.

Net: tests +122 (8785 → 8907, 0 failing after the closeout fix; 249 ignored); Rust LOC +9 267 src / +9 818 total (662 356 / 710 808); source files +7 total / +6 outside `tests/` (1191 → 1198 / 1102 → 1108); workspace members 34 (unchanged); open issue dirs +63 (4841 → 4904). Bench: refreshed at `a37fcba3c` (21 commits behind the close, within the 30-commit gate). The next refresh boots with auto-exposure on (`a070baaad`), so compare wall/fence against the record, not tone.

---

## Session 91 — "Ford v Ferrari": a measured performance teardown finds MedTek's frame time in a TLAS sort key, and four new audits feed the fix wave  (2026-09-23 → 2026-09-27, `e1282518..bad6ef2e`, 128 commits)

Session 90 ended with an uncontrolled bench matrix reading slower than the record, and no way to tell code from content. This session measured before changing anything. The 09-23b performance audit and its 09-26 follow-ups used matched captures, one engine at a time, and kept every run in `docs/audits/BENCH_*_2026-09-26.tsv`. They found that FO4 MedTekResearch01 was losing most of its GPU frame in a TLAS whose equal-BLAS leaves were reshuffled every frame, and that ReSTIR reuse was reading the wrong light whenever lights re-sorted. Around that work, gameplay (09-24), renderer (09-24 and 09-26) and exterior (09-27) audits filed 106 new issues. The fix wave closed most of the gameplay and 09-24 renderer findings, and three features landed beside it. Closing the session found HEAD's workspace test build broken by an env-var rename. It is fixed in this closeout.

- **Performance (diagnostic captures, not the record).** `5eb07a4f3` sorts TLAS instances by `(BLAS address, EntityId)` and forces a BUILD when membership changes. In a MedTek capture (ray tier 0, Native AA, 1280×720, 120 frames), main GPU time fell from 332.9 ms to 65.9 ms (`PERFORMANCE_MEDTEK_FIX_2026-09-26.md`). `186234944` gives lights a stable ECS identity plus a previous→current remap, because ReSTIR had been persisting an *array index* while about 190 of Kendall's 214 slots changed position each frame. `GpuLight` grew from 64 B to 80 B. That fix unblocked an early-fragment-test opaque pipeline. The first prototype of that pipeline had been rejected on a visible dark band in Kendall; after the fix it cut main GPU time by 30.2% on MedTek and 25.2% on Kendall. `078f650ec` makes registries `Arc` snapshots, keeps trigger occupancy sparse, and uses read-only Rapier access. It also spawns CSG precombines cooperatively in groups of at most 8 submeshes and adds five raster-phase GPU timers. `e2f99ad55` and `88c23887b` move dynamic RGBA updates into the frame command buffer and cull composite apertures. They also gate volumetric visibility work, read NIF bulk arrays with one checked copy, and add ground-cover and volumetric inject/integrate timers. `0925f7926` extends GPU memory and workload telemetry. The P2 fixes from the 09-23b audit are #4790–#4802. Two methodology corrections came out of this work: the GPU fields on the `bench:` line are last-completed-frame snapshots, not capture averages; and #4808 moves the start of `gpu_main` from TOP to COMPUTE.
- **Renderer correctness (09-24 audit, #4827–#4850).** `drawIndirectFirstInstance` is enabled, and every indirect consumer is gated on it (#4827). Other fixes: the fog profile lane clamp (#4828); the palette `boneWorld` range (#4829); DDS channel widening (#4830); depth decodes no longer use the authored fog range as projection planes (#4831); the window-portal escape ray (#4832); the TLAS instance map is capped at the real SSBO capacity (#4833); NoLighting geometry is a non-occluder only when blended (#4834); header-only 16/24-bpp DDS files are rejected (#4835); BGSM metalness is no longer derived from a disabled specular block (#4836); `MorphSlot::destroy` (#4838); and portal-sky clouds are lit by the exterior sun (#4839). Several source-scan tests were passing only because they matched their own literals. Those were fixed (#4841, #4842, `6e60cdd83`, `f803cd6a5`, `a04f6b777`), and a ratchet was added (`0b2bbceca`). The shader-struct contract now covers the sixth `GpuInstance` copy and the ground-cover mirrors (#4849/#4850, `7c9c76cd1`).
- **Gameplay (09-24 audit).** The theft rule recognizes the player, reads cell ownership, and seeds the player's factions (#4699). Loose items can be taken, disabled refs cannot, and stacks keep their count (#4697/#4698/#4706). A dead player cannot act (#4701/#4707). Skyrim Draugr now get the combat marker and play their death animation once (#4700/#4708), which closes Session 90's P2 caveat. An SDK batch that zeroes Health kills the actor (#4702). Combat suspends the ambient package (#4703/#4704). Pickup tombstones survive a same-cell save/load (#4695/#4818). Templated NPCs take outfit and level from their TPLT terminals (#4812/#4696). Smaller fixes: #4705, #4711–#4714, #4825/#4826, and the P2 persistent-scratch fixes #4611–#4614.
- **HUD and UI.** Fixed the Scaleform HUD's same-thread `HudControl` deadlock (`2b5bdebd8`). The always-on HUD's render and readback are now paced (#4717). `--hud` picks FO3 or FNV from the load order (#4718). MenuXml raster loops are clamped to the framebuffer, and a NaN depth no longer panics (#4715/#4716).
- **Exterior, water and LOD.** WATR noise layers now read in the record's frame and run downstream: #4727, #4728, #4734 (no fabricated due-south current), and #4900 (NAM0). `.btr` normal maps shade in model space (#4632). Legacy distant-terrain quads keep their authored orientation (#4898). `WindField.direction` is declared in one frame (#4729). Ground colour couples to grass (#4056). LAND cover affinity comes from the LTEX editor ID (#4899). `merge_from` carries `landscape_grasses` (#4904). Tooling fixes: the LOD corpus probes (#4736/#4737) and the CI gate path (#4730). The 09-27 exterior audit filed 40 issues (#4898–#4937); four are fixed.
- **Features.**
  - Interior godrays and sky apertures (`0572bfd5a`). The handoff in `docs/engine/interior-godrays-status.md` rates it a working vertical slice, not a verified all-titles feature.
  - EXAL ground cover Phase C (#4413): every GRAS record draws its own model through `groundcover_models.comp`. Checked with validation on Skyrim Tamriel 2,-4 (27/27 models, 2 219 instances) and FNV Lake Mead.
  - Ambient faction hostility (#4414): AIDT is decoded per game, and `faction_hostility_system` runs every 0.5 s with a line-of-sight gate.
  - IMGS/IMAD image spaces are decoded and composed (#4416).
  - A first slice of the magic runtime (refs #4415, still open).
  - `SoundCache` became a world resource, and water audio routing was added (`546366364`, `2f8538334`).
- **Parsers, NIFAL and animation.** Starfield NIF parsing is now 100.00% clean (#4440, #4439, #4269). Own_Emit reads the CRC-era flag (#4279). The SPT walker desync is traced to two mis-sized dictionary entries (#4122). The `.high.` LOD variant is counted in the census (#4468). HKX clip-cycle policy is decided inside the boundary (#4563). Particle and LOD fixes: #4552, #4553, #4560, #4561. A NIFAL doc-rot sweep covered #4554–#4559.
- **Tooling, and two breaks found at close.** `63c0aee3b` settles Skyrim SE on one environment variable, `BYROREDUX_SKYRIMSE_DATA`. This is the same failure class as #3741, recurring for Skyrim. The commit also raised the debug CLI read timeout to 30 s and added canonical menu names. It broke two things. First, `byroredux-hkx`'s tests named `byroredux_plugin` without depending on it, so `cargo test --workspace` did not compile at HEAD; this closeout adds the dev-dependency. Second, `playable-smoke.yml` still exported the old variable name; this closeout fixes it.
- **Left open at close.** Clippy `-D warnings` is still red at `crates/hkx/src/animation.rs:354` and `crates/menuxml/src/parse.rs:749`, as well as #4765. All 19 findings from the 09-26 renderer audit (#4879–#4897) are open, including #4879 at HIGH. 36 of the 40 exterior findings are open. About 21 performance issues that `PERFORMANCE_FIX_STATUS_2026-09-26.md` marks Implemented have no citing commit. The traceability audit was not run at this close.

Net: tests +264 (8521 → 8785, 0 failing; 240 ignored); Rust LOC +22 518 src / +23 662 total (653 089 / 700 990); source files +18 total / +18 outside `tests/` (1173 → 1191 / 1084 → 1102); workspace members 34 (unchanged); open issue dirs +108 (4733 → 4841). Bench: the record is 708 commits stale (R6a-stale-22). The harness gained columns (#4800, `88c23887b`), and `gpu_main` now starts at COMPUTE (#4808). The next refresh therefore has to re-run both sides on the current harness.

---

## Session 90 — "The Hurt Locker": the rebuilt audit roster runs every owner, and the fix wave defuses its findings one by one while the bench matrix quietly reads slower  (2026-09-21 → 2026-09-23, `73aaed7b..5570c221`, 129 commits)

Session 89 rebuilt the audit skills and ran only the five new owners. This session ran everything else. Every owner ran over 2026-09-21/22, including all six per-game audits, and a four-leg volumetrics-deep suite ran on 09-23: 34 reports landed in `docs/audits/`. The window is mostly the fixes those reports drove, taken one issue per commit. A lot of them are bombs in the literal parser sense: MenuXml `<include>` expansion that grew exponentially, HKX string memory that grew quadratically, and a 17 KB clip that decoded to 610 MiB. Four feature commits landed beside the wave. The largest, `b9e961eeb`, carries far more than its docs-only message says. The same commit added a 75-run bench matrix at `cb44d99f6` that nobody folded, and it reads mostly slower than the record (see Net).

- **Audit fan-out and traceability.** 2026-09-21: character, concurrency, ECS, ESM, exterior, gameplay, NIF, NIFAL, parsers, performance, physics, renderer, safety, UI. 2026-09-22: Oblivion, FO3, FNV, Skyrim, FO4, Starfield, audio, legacy-compat, papyrus, regression, runtime, save, scripting, SpeedTree, tech-debt, tooling. 2026-09-23: renderer/safety/performance/concurrency over volumetrics. Issues filed through #4789. 171 closed in the window. 105 closed through in-window `Fix #N` commits, and all 66 others already had their archaeology: a pre-window fix commit, or a close comment naming the commit (bare siblings in `Fix #A, #B` and `Docs #…` sweeps). 186 issues open at close.
- **Renderer.** Per-game PBR ceilings (#4566). AgX clamps in log space, so highlights reach white again (#4578). Tonemap operator ids are generated into `shader_constants.glsl` (#4584). Exposure meter: the UBO is pinned in the block-size table (#4585), each slot adapts over its real interval (#4590), raw debug views are gated (#4591), and the average divides by the real sample count (#4597). Caustics: glass occlusion uses linearized depth (#4588) and the water visibility ray is masked to opaque layers (#4589). The FSR recovery blit reads the image's actual layout (#4592). The device-writes host flush now happens before `end_command_buffer` (#4602). Legacy FX cards rejoin the non-occluder mask (#4576). Debug-view fixes (#4582, #4583). `composite.frag.spv` was recompiled and pinned (#4577). The volumetrics-deep fixes: the froxel XY divisor fits `maxImageDimension3D` (#4781); the stale TLAS is withheld from compute ray queries after a failed build (#4779); froxel jitter is formed in fixed point (#4776); the lapsed combustion residual is dropped (#4775); and the fog params go in declared order (#4773). The end-of-frame scratch shrink moved out of `draw_frame` under a budget (#4767).
- **Parsers and ESM (the untrusted-input bombs).** HKX string memory is linear, and its sample cap is relative to the file's blocks (#4648/#4649/#4655). The MenuXml include bomb and `.fnt` panics are fixed on the `--hud` path (#4650–#4652). BA2 validates `name_table_offset` (#4670). BSA/BA2 count duplicate keys (#4671). VDF recursion is capped and `installdir` contained (#4673). BGSM/BGEM strings decode lossily (#4672) and report version-over-ceiling (#4664). EGM deltas are scaled int16 (#4653) and EGT is planar signed chars (#4668). ESM: TES4 light/medium master bits per game (#4639), Oblivion 8-byte LVLO rows and LVLD 0x80 (#4638), a recalibrated inflation ceiling for 82 Starfield SFTR records (#4640), FO4 terminal text (#4641), LTEX.GNAM as an array (#4642), FO76 HEDR no longer pinned (#4643), GRUP skips clamped to the parent (#4644), and the TRDA payload decoded (#4645). Six corpus-sweep gaps were closed across five titles (#4665).
- **Physics, character, gameplay.** The explosion recovery reads a dynamic-body index and carries a counter (#4682/#4683), with three uncovered edges pinned (#4687); FO3's ~1e12 BU first solve on restore is now its own root-cause issue (#4772). The query pipeline advances incrementally (#4685). NPC locomotion constants are derived from their sources (#4689). A dead combatant's corpse is no longer teleported to the origin (#4693). CHARAL: TPLT resolution is hoisted behind `ResolvedNpc` (#4457); FO76/Starfield claim no NPC stat model (#4453); the player carries `CharacterLevel`/`Background` (#4678) and PlayerOnly rows (#4674); the vital-pool roster lives on the profile (#4679); HUD bars resolve AVIF ids per load (#4675); PlayerRef `0x14` resolves through the shared resolver (#4694); and a charal doc-rot sweep landed (#4454–#4463). Water: the player sampler composes flows additively (#4691), Starfield concentrations normalize at the WATAL boundary (#4285), and a `WaterSurfaceMesh` component is added (`17c01a4e`).
- **NIFAL.** Material sinks, glass provenance split, and once-only script persistence (#4282/#4283/#4334). Flipbook frames resolve through the role table (#4426). The BGSM envmap fill is gated (#4428). Starfield single-channel kinds are parked by name (#4429). A dead NIF texture path yields to the sidecar chain (#4636). Completeness guards now match the code, not the prose (#4411).
- **Features.** `b9e961eeb` shipped five features: (1) Starfield's metric scene data is lifted to Bethesda units once, at both parser boundaries (`nif/import/units.rs`, `esm/records/spatial_units.rs`); (2) immutable geometry is shared by exact content (`mesh/geometry_sharing.rs`); (3) a static BLAS working set; (4) direct interior loads spawn on the authored `COCMarkerHeading` (`cell_loader/interior_spawn.rs`); (5) new Cornell RT-oracle rungs and `scripts/lighting-game-matrix.py`. `ff1b48d7` tracks mesh-upload provenance, with a shared-mesh oracle rung. `5570c221` adds spawn-time skin-seam blending for runtime-assembled Oblivion/FO3/FNV NPCs (`npc_spawn/seam_blend.rs`), head-part textures on RACE, and dismemberment caps identified by body-part data.
- **ECS, CI, tech debt.** The #4572 hierarchy walks are guarded and paired with `HierarchyTraversalGuard` (#4769). The access-declaration guard sees mode and whole names (#4573), and six exclusive systems got their missing Access rows (#4574). CI's validation lane reaches Vulkan (#4596) and clippy runs even when tests are red (#4595). `storage_util.rs` became a module (#4768), and an orphaned renderer test was restored (#4766).
- **Left red at close.** The clippy `-D warnings` gate is red again from two fixes in this window (`a323138d` hkx, `20faaf89` menuxml), on top of the still-open #4765. #4700 was verified against HEAD: Skyrim's production route never inserts `DraugrCombatAnim`, so Session 89's P2 combat tail does not fire on the target game. #4752 (an unauthenticated, default-on debug port with file read/write) is open at HIGH.

Net: tests +135 (8386 → 8521, 0 failing; 233 ignored); Rust LOC +10 637 src / +12 103 total (630 571 / 677 328); source files +15 total / +13 outside `tests/` (1158 → 1173 / 1071 → 1084); workspace members 34 (unchanged); open issue dirs +224 (4509 → 4733). Bench: the uncontrolled `cb44d99f6` matrix has 19 of 25 medians slower than `4c9a5b36` (Cornell −19% to −26% on every config), but every scene fingerprint differs from the record and no same-machine control was run. The record is now 579 commits stale (R6a-stale-22).

---

## Session 89 — "Moneyball": the audit roster is rebuilt from yield data, and the audits it drives feed a 94-issue fix wave  (2026-09-19 → 2026-09-21, `959ff551..f97775ca`, 143 commits)

Every audit run loads its whole skill file, and the skills had rotted in both directions: 1.09 MB (~272k tokens) of text, `_audit-common.md` alone 56 KB loaded on every run, three hand-kept copies of "who owns what" that drifted independently, and no owner at all for the code that had dominated the last five sessions (ground cover, sky, water translation, the gameplay layer, the non-NIF/ESM readers, the SDK and debug tooling). Historical yield data (some 670 reports under `docs/audits/`) showed no skill was dead — the lowest recent average was ~1.6 findings a report — so the work was to cut narrative, add owners, and make every run delta-scoped rather than to delete audits. The rebuilt skills were then run immediately, and the findings they produced are most of this window's fix commits.

- **Audit-skill overhaul.** Audit skills 28 → 33 and total skill text 1 087 178 → 659 835 B (−39%); `_audit-common.md` 55 914 → 9 386 B (`a43b19603`, `41aed20e`). Five new owners: `audit-exterior` (EXAL/SKYAL/WATAL translation + ground cover + sky bake), `audit-gameplay`, `audit-parsers` (bsa/bgsm/sfmaterial/hkx/facegen/menuxml/game-detect), `audit-tooling` (SDK, debug server/protocol, launcher), and `audit-papyrus` split out of a 119 KB `audit-scripting` (now 36 KB + 16 KB). Renderer dimensions 23 → 12. Every dimension now carries `Paths:` / `First step:` / `Guard:` lines, so a run scopes to the dimensions whose paths changed since the last report (the shared "delta-first" protocol) and cites the guard test that already enforces a mechanical invariant instead of re-deriving it. One ownership map (`_audit-owners.md`, 136 path rows) replaces the three shadow copies; `_audit-route.sh` routes a diff through it, `audit-suite` derives its sets from it (`--area` / `--changed`, replacing ~27 hand-kept presets), `audit-regression` selects issues by churn on the files changed since its last sweep instead of "the last 50 closed", and `_audit-validate.sh` now fails on an unowned crate, a dead owner row, or an owner with no skill (replacing the hand-maintained "Crate count: N" literal). The slim-down dropped a vocabulary pin that a source-scan test audits, caught and restored the next day (`33d987ba`) — the guards-audit-the-docs design working as intended. Corrections found on the way: the renderer skill's teardown, TAA-order, bloom and hash-function premises were all stale, the AI systems are default-on (only `BYRO_NO_AI_LOCOMOTION` remains), and a `bench-stats` command it cited never existed.
- **Audit waves the new skills drove.** Exterior (#4480–#4509), Papyrus/pex (#4471–#4479), renderer (#4510–#4542), NIFAL animation/material (#4396–#4407, #4546–#4566), tech-debt (#4567–#4570), character (#4447–#4463) and the 2026-09-11 backlog (#4145–#4207); 146 issues closed in the window, 94 of them through `Fix #N` commits and every one of the remaining 52 carries a close comment naming its commit. A further concurrency / ECS / NIF / performance / renderer / safety sweep dated 2026-09-21 was still unpublished at close.
- **Gameplay slice — P2 tail, P3, P4 fixture.** P3's container browser, take-all, minimal theft rules and visible player equipment (`479163836`); native HUD vitals bars and objective text with a live pixel-verified gate, `p3-hud.sh` (`db39fe00`, `31357d15`); live re-equip reconcile via `equipment_appearance_system` (`24ccc8f7`); the P2 combat tail — Draugr attack/hit/death takes and combat sounds through a new `systems::combat_anim` (`ec3a18d2`, fixture `c5f45613`); the P4 fixture frozen on MS01 `0x00018B4B`. Player `ActorValues` are stamped from the base NPC record (`eb378430`, #4458), loot transfer got its missing production caller (#4464), and `FORMAT_MAJOR` moved to 25 with the required `picked_up` field (`340799d6`, #4465). #4466 records the prevention gap behind it: the bin crate shipped uncompilable across two commits because the default toolchain could not build it and nothing caught it.
- **HUD / UI.** FO3/FNV per-game profiles on the MenuXml HUD driver (`d574d9bd`) and a Fallout 4 Scaleform HUD behind `--hud` with smoke tests (`62fc0bf2`); the frames-in-flight tripwire now covers the HUD overlay rotation (#4516).
- **Renderer correctness.** The water push-constant block now fits its declared 16 B range (#4510/#4534); TAA's raw-view jitter is gated (#4513) with a #3572 doc-rot sweep (#4524/#4530); DDS uploads hardened against untrusted input, a staging-pool capacity fix and real extent validation (#4511/#4512/#4515); every material byte view goes through one bounded `byte_view` (#4445/#4521) and `GpuMaterial` is interned once (#4442); detail/tint GLSL arithmetic pinned (#4520). Water: reflection intensity was four serial authored multipliers (#4543), directional scroll is confined to the flow axis (#4544), caustic deposits are gated on visibility (#4545, `0418ac76`). SSAO's kernel operating point made contact occlusion visible (`09d9bc6f`); model-space normal maps decode through the source-to-renderer basis flip (#3922); authored Environment Map glass classifies as glass again (#4392).
- **Renderer features.** An AgX tonemap operator and an auto-exposure meter pass with live console controls, both opt-in (`--tonemap agx`, `--auto-exposure`; `c5663fe3`, `d5438241`). The volumetric fire quality wave: single-pass BFECC advection recovers the detail semi-Lagrangian transport smears (`10798823`), spectral soot and a phase lobe on froxel local lights (`1e1bca8f`), multiple-scatter compensation (`33d253b7`), and a game-data-independent `--combustion-lab` golden frame, which required generalising the harness from one cube-demo case to named cases (`7cdc0c7f`). Facing-ratio and ReSTIR-light debug modes (`f97775ca`).
- **NIF / NIFAL / animation.** One rotation sanitizer and NaN-inclusive static-pose gates (#4396/#4397, `d53be91b`), plus a finite gate on the static `NiTransform` boundary (#4549); overflowing B-spline rotation samples are skipped, not replaced with identity (#4406); particle spawn cones use the emitter's composed orientation (#4398), birth rates resolve behind opaque sibling controllers (#4467), an authored-zero emitter budget keeps the preset (#4550); GPU morph slots are created where the read gate can reach them (#4399); MSWP re-merge, clamp-mode latch and BGSM winning-slot authority fixes (#4400–#4402); `_msn` slots declare model-space normals at the translate boundary (#4548); the walk_anim/cinematic lock-order cycle is broken (#4546); `BhkPlaneShape` is stated to produce no collider and counted in the spawn census (#4407).
- **Exterior and plugin.** HNAM sun dimmers carry through cross-fade and promotion (#4481/#4485); `env.health` gates `WaterMaterial`, weather fog and every `FogMedium` field (#4483); WRLD/VTXT wire floats are finite-gated (#4484/#4487/#4495); the packed LOD word's 22-bit serial mask fixes precision loss after ~19.4 h uptime (#4498); FO76's baked object-LOD family joins the `BakedBto` scheme (#4488); the exterior smoke harnesses were hardened and wired into playable-smoke (#4489/#4491/#4492/#4506/#4508). CELL `XEZN` is parsed and tested (#4173, `encounter_zone_form` fixtures #4480), and the loose-strings probe is case-insensitive (#4176/#4178).
- **Papyrus / pex.** Construct continuation no longer skips newlines (#4472), a case-insensitive auto-state collision marks exactly one auto state (#4473), lexer diagnostics cover `0x`, exponent shapes and CR-only files (#4479), the `MAX_OPCODE` transmute invariant is pinned at compile time (#4475), and the `is`-to-Cast lowering is bookkept as the third Champollion departure (#4477).
- **Tech debt and infrastructure.** The clippy `-D warnings` gate was red under rustc 1.96 (an undocumented `unsafe` in `texture.rs`, a collapsible-if, menuxml/plugin/bin-crate buckets) and is cleared (`a62d06d6`, `82bc3493`, `92a633ce`); ground-cover telemetry moved into `groundcover_stats.rs` (#4568) and character spawn planning out of `scene.rs` (#4569). `ratatui` 0.28 → 0.30 and `crossterm` 0.29 clear an `lru` Stacked-Borrows advisory (`052891f2`). Engine-facing identifiers drop the Havok brand — `AnimationTarget`, `IdleClipCatalog`, the packed-collision proxy trio (`4dca737e`).

Net: tests +196 (8190 → 8386, 0 failing); Rust LOC +19 882 src / +21 267 total (619 934 / 665 225); source files +32 total / +28 outside `tests/` (1126 → 1158 / 1043 → 1071); workspace members 33 → 34 (`crates/menuxml`, landed in Session 88, first counted here); open issue dirs +127 (4382 → 4509); audit skills 28 → 33 and −39% text; bench-of-record `4c9a5b36` now 449 commits stale (was 297; R6a-stale-22).

---

## Session 88 — "The Usual Suspects": the Oblivion HUD ships, and the composite "corruption" turns out to be told by an unreliable narrator  (2026-09-18, `5f3c7ec2..162428651`, 5 commits)

The M48.4 slice — Oblivion's XML-menu HUD over the live frame — had two
user-visible complaints left: elements "overlapping in the wrong way" and a
render path that "crushed the CPU/GPU". The perf half fell quickly (per-frame
`update_rgba` reallocation → change-signature skip + 33 ms cap + triple-buffered
in-place `write_rgba_inplace` uploads: wall_fps 52 → 80, ui_ms 16.3 → 0.3).
The visual half resisted: for most of the session the composited frame
appeared corrupted — bars "decimated to scattered saturated pixels", TAA and
FSR3 behaving differently — while the CPU-side rasterizer verified correct.

The resolution had three layers, each a measurement artifact rather than a
renderer bug: (1) the hand-rolled PNG analyzer only implemented the
Sub/Up filters, so Paeth/Average rows decoded as garbage — including,
invisibly, inside the smoke gate, which had been passing on filter
artifacts; (2) once decoded correctly, the composite proved
**pixel-identical** to the CPU frame under both upscalers (a synthetic
full-frame test pattern confirmed the overlay end-to-end, 96% coverage,
exact checker colors); (3) the remaining "health bar ignores the pin"
signal was the red classifier admitting the trough's cream ornamentation
(254,221,161 passes r>g+30) contiguously with the fill.

- **The real bug** — `blit` stretched every texture into its tile rect,
  treating zoom=-1 (the CS Wiki's *explicit* stretch directive) as the
  default. The ribbon art is power-of-2 padded (256 px wide, ~164 px of
  ink) and the authored bar width is a fill fraction of the *ink* width,
  so the pad got squeezed into the bar: a constant ~63%-width health bar
  at every value — the "overlapping/overglow" look. Fixed to the
  documented contract: unzoomed draws texel-1:1 **clipped to the tile
  rect**, zoom scales then clips, only `&scale;` stretches. Pinned
  1.0 → 0.35 now shrinks the fill's contiguous red run 158 → 53 px,
  crate and engine agreeing, across all three overlay buffers.
- **tex.dump** — the throwaway texture dumper became a `tex.*` console
  command: `tex.dump <bsa> <texture> [out.png]` opens any archive on
  demand, resolves the three menu resolution sets, decodes DDS or `.tex`
  font atlases, writes PNG (renderer's `image` dep re-exported; no new
  binary-crate edge). Live-tested from byro-dbg on ribbon art, a font
  atlas, and a miss.
- **Smoke gate rebuilt** — full five-filter PNG decode, script-dir
  resolution fix, strict fill classifier, pinned-both-captures with
  settle delays (the boot bars are actor-driven live `ActorValues` —
  the mine's NPCs feed them — not deterministic fulls; and the HUD
  render is 33 ms rate-limited, so pipelined pin+capture pairs
  photograph the previous state).
- **Known issues filed** — water pipeline declares a 16-byte push-constant
  range its 28-byte shaders exceed (validation error every startup), and
  a BC2 mip-chain staging copy overruns its buffer by 8 bytes on long
  streaming runs.
- **Docs** — ROADMAP M48.4 entry, `docs/engine/ui.md` MenuXml section
  (crate layout, zoom contract, engine integration, debug knobs), AGENTS
  tree, smoke README row.

Net effect: menuxml blit contract fixed + tex.dump + rebuilt smoke gate;
full workspace 8 218 tests passing, `m48-4-oblivion-hud.sh` green
(158 → 53 px), HUD overlay cost ~0.3 ms/frame.

## Session 87 — "The Long Walk": ambient NPCs walk instead of sliding, and a lighting/material fix tail closes four open issues  (2026-09-17 → 2026-09-18, `b2fa5c2a..5f3c7ec2`, 19 commits)

M42's package runtimes had been complete but dormant: six locomotion procedures and sandbox seating sat behind per-procedure opt-in env gates, so walkers slid on their spawn idle pose with no authored walk clip ever verified against an archive. This session flipped that default on and closed the gap between "the AI decides to walk" and "the character visibly walks" (M42.10/M42.11), then spent the rest of the window on a lighting and NIFAL material fix tail — four of which closed real GitHub issues without the commits having carried a closing keyword, caught and reconciled as part of this close.

- **Ambient locomotion (M42.10/M42.11).** Locomotion procedures and sandbox seating now walk by default with a kill-switch, instead of requiring seven separate opt-in env gates (`913fd39d`). NPC walk speed now derives from the authored clip's own stride instead of a fixed 100 u/s that fought whatever gait the clip played, and male/female/child KF-game humanoids each get their own body-class walk clip instead of sharing the male `mtforward.kf` (`774560dc`). `5f3c7ec2` reconciled ROADMAP's Tier table, `docs/engine/npc-spawn-ai-packages.md`'s per-procedure gate descriptions, and `docs/feature-matrix.md`'s AI/behavior entry with the now-live configuration.
- **Lighting.** Starfield `LIGH` spotlights now key off the dedicated `DAT2+56` Light Type enum instead of the `0x200` flag bit, which the now-published xEdit legend confirms is "Focus Spotlight Beam", not a spot-shape bit (`6c45c5bd`). The falloff-exponent sentinel now resolves per layout generation (1.0 for Skyrim, 2.0 for pre-Skyrim) instead of one shared 1.0 reaching every game and flattening FO3/FNV/Oblivion's authored quadratic falloff (`6b4e6252`). Oblivion's HNAM sunlight dimmer, parsed since #537 but never consumed, now translates onto `WeatherDataRes` so exteriors stop rendering the raw undimmed NAM0 sun palette (`df59c636`). The unflagged-ESM-light visibility policy (`ARCHITECTURE|DYNAMIC_ACTOR` vs NIF-direct full-omni) moved from an inline bool into a named, doc-tabled `VisibilityMask::for_legacy_local_light` decision table (`c5a09a78`). The light-overflow warn now cites the real drop policy — `collect_lights` has sorted by descending `gi_priority_score` since #1800, so `MAX_LIGHTS` drops the lowest-scoring tail, not "storage-iteration order" as the stale wording claimed (`8ad6b0de`). The oversized-reach canary on derived combustion lights, deleted wholesale with the `fire_lights` refactor, is back to guard the transported-field reduction (`bfc4f4e6`).
- **NIF / material boundary.** `MaterialInfo::texture_set` no longer double-counts the detail role's sRGB-decoded sample against a linear-space neutral — a producer-declared `detail_neutral` now flows NIF import → translate → `GpuMaterial` → GLSL, `GpuMaterial` grows 428 → 432 B (#4422). The tint role only fires for an alpha-bearing tint DDS now; vanilla `_sk.dds` tints are alpha-less DXT1, so the weighted mix was collapsing Skyrim skin to 1/5–1/200 of its diffuse (#4423). FO4 texture-set slot 7's `_s.dds` now routes to a new `SmoothSpec` role instead of feeding two-channel BC5 into the specular-colour multiply, which was zeroing every direct highlight's blue channel (#4424). A non-canonical 92+-shape `XCLL` (cross-game plugin injection, corrupt authoring) now only takes the ambient-cube-plus-specular/Fresnel arm on games whose canonical size sets actually contain that shape (`efe15eca`). `NiAmbientLight` scoping stays parked — a four-game census (Oblivion+SI, FNV, Skyrim SE, FO4) found zero vanilla instances with non-black color or affected-node scoping (`10d071cd`).
- **Investigation.** #3305 (shadowless creature actors) narrowed to a skinned-BLAS first-sight failure path: an entity whose per-entity BLAS never built on its first frame emits no TLAS instance and stays invisible to RT while raster still draws it, and the refit path defers retry rather than catching a failed first build (`b73d251c`). Still open — needs a RenderDoc capture to confirm, per this project's own no-speculative-render-fixes convention.
- **TAA/FSR parity.** TAA now resolves on the same post-composite scene tap FSR consumes instead of the raw pre-composite direct-HDR attachment, so sky, denoised indirect, volumetrics, caustics and bloom are no longer excluded from temporal resolve on the `--upscaler taa` fallback path (#3572).
- **Issue-citation reconciliation.** Four issues (#3572, #4422, #4423, #4424) were genuinely fixed by this session's commits but referenced their issue number in the commit subject (`(#N)`) rather than a closing keyword; all four closed with comments citing the landing commit as part of this session-close. #4433 (a comment naming a future NIFAL fix) is a legitimate forward-looking reference, left open.

Net: tests +24 (8166 → 8190, 0 failing); Rust LOC +2 854 src / +2 928 total (600 052 / 643 958); source files +4 (1122 → 1126 total, 1039 → 1043 outside `tests/`); open issue dirs +1 (4381 → 4382, net of the four closes this session plus new filings); workspace members unchanged at 33; bench-of-record (`4c9a5b36`) now 297 commits stale (was 277 at Session 86 close, tracked as R6a-stale-22).

---

## Session 86 — "Extraction": VulkanContext splits into sub-structs, inventory and loot persist across reloads, and a same-session regression is caught and fixed  (2026-09-15 → 2026-09-17, `b0068f95..ac1d44f5`, 87 commits)

Session 85 closed a 45-issue audit-fix tail but left `VulkanContext` as a large flat struct after months of feature growth, and the RPG-systems side — inventory, loot, consumables, player feedback — still had no persistence across cell reloads or respawns. This session split `VulkanContext` into logically-scoped sub-structs across five commits, then spent the back half building out gameplay systems: persistent reference state for looted NPCs and containers, leveled loot expansion for Fallout 76, timed restorative consumable effects, and a transient `PlayerNotifications` HUD channel. A long tail of renderer correctness fixes, ground-cover/water/audit doc corrections, and two new compat audit reports (runtime telemetry, Starfield) closed out the window. The close ritual itself caught a live regression: two structural guard tests were red at HEAD, both traced to the same commit and fixed before this entry was written.

- **Renderer: `VulkanContext` decomposition.** Five commits regrouped the context's fields into cohesive sub-structs — reprojection history (`f5267e1b`), per-frame scratch buffers (`59307d4a`), swapchain-lifetime render targets (`10ee872b`), the post-processing chain (`27a163b1`), and overlay/capture state (`bb9493de`) — plus pulled the context's telemetry accessors and pure data types out on their own (`9951c14e`), extracted four per-frame hooks out of `render_one_frame` (`5b4eae2c`), and split `setup_scene` into its seven phases (`c03934bf`). A follow-up fixed the formatting drift the splits introduced (`c1502ef9`) and corrected a stale `ScratchBuffers` handle claim in docs (`112f7d4b`). The golden-frame baseline was regenerated and its staleness guard flipped back on (`b23c92e2`, `970e8b8b`).
- **Gameplay: persistence and inventory.** `PersistentReferenceStates` now captures inventories, equipment and actor state before cell teardown and restores them on respawn, with NPC placement identity stamping so only the looted instance of a shared base actor restores (`d8255b2e`). `NpcLootAppearance`/`RestorePart` defer corpse appearance restoration and hide worn gear until the NPC is fully looted (`0c8ce1f5`). `expand_leveled_loot` resolves container loot into `(form_id, count)` stacks for Fallout 76's LVLO/LVLV/LVIV leveled-list variants, and Oblivion `CLOT` records now enter the inventory (`3cbf3674`).
- **Gameplay: consumables and feedback.** `ConsumableEffect`/`parse_effects` decode ALCH effect chains for Skyrim and FO3/NV, with `MgefRecord.instant_restoration_av` for game-local actor values (`4c005332`, `caea8e62`). `TimedRestorations` + `restoration_system` apply restorative effects over elapsed simulation time, and `HardcoreMode`/`IsHardcore` land for New Vegas (`2e2f40b2`). `PlayerNotifications` replaces the old debug-only `SaveLoadNotifications` channel with an 8-message queue rendered in the HUD without debug panels (`ae25ade3`).
- **Gameplay: spawn, load screens, scripting attach.** Character spawn now prioritizes explicit camera positions and runs capsule overlap checks so NPCs don't spawn inside doors or solid objects (`c03d6d6f`). LSCR loading-screen records parse through a new `LoadScreenRecord`, replacing the `MinimalEsmRecord` stand-in (`40bd9c19`). Scripts now attach on both logical-actor-stub paths (`c60a7b6b`), saves are gated on `SetInChargen` (`2f36373c`), and every shader-consumed `Material` scalar is `mat.set`-able from the debug CLI (`d38d3a12`).
- **NIF / physics.** Ball-and-socket, stiff-spring and chain constraint `CInfo`s now decode (`5172f5e2`). NIF loading was simplified and `spawn_embedded_animation_player` now owns the animation-player hierarchy explicitly; ragdoll solver iterations were increased for stability, and a new `p5-save-restart.sh` smoke test verifies character pose survives a process restart (`00a8a1ee`). FaceGen tint override is now keyed on `FaceTint` heads (#4421), BGEM effect data merges into the NIF payload (#4425), and flipbook frame textures release on cell unload (#4427). Fallout 4 previs headers now recover their owning cell's grid (`00b75ed0`), and `TPLT` template-stat resolution walks the whole inheritance chain instead of stopping partway (#4086).
- **Renderer correctness and perf.** BLAS budget now recomputes after the upscaler recreates (`2798905b`), static-BLAS recovery moved onto its own path and reports batches at their real scope (`fa428397`, `ac8844146`), the pipeline cache persists across blend-variant compiles (`26cea0bb`), instance SSBOs allocate at a working capacity and grow instead of over-provisioning (`5e778119`), bone-palette dispatch narrows to changed slots only (`eb7c8204`), and `GpuMaterial` now hashes its bytes instead of walking fields for change detection (`479ce526`). Ground cover picked up a second LOD-tier bit (`bae4ee96`), pipelines rebuild on a surface-format change (#4307), counter seeds sequence after the zero fill (#4293), the boundary-material guard walks the whole spawner tree (#4302), and blades jitter with a debug-view albedo output (`6431838b`). Flipped normal maps gate on their own alpha channel (`c9d4f007`), each `WTHR` cloud layer gets the mip its own frequency calls for (#4230), cloud height fraction derives from radial altitude (`b20a51cd`), and two new debug render views (`water_term`, `water_normal`) landed (`7c3f182e`).
- **UI/Scaleform.** The Skyrim/AVM1 host `GameDelegate` catalog was measured against and regenerated from the shipped AVM1 corpus sweep (`ba13f8c4`, `900c5d23`).
- **Audits, docs, tech debt.** New compat audit reports for runtime telemetry (`fb4db015`) and Starfield (`8227c852`) were published; the runtime-audit baseline was re-pinned to renderer-static and re-baselined (#4417–#4420). A stale-status sweep corrected docs and code comments across 11 issues (`4127533e`), and audit-skill anchors were repointed at the split NIF-shader module (#4446) and fenced layout paths (`db70595e`). Tech-debt work split the ESM records barrel and NIF shader family files (`eaa94b49`), the scripting `apply_effect` 29-arm match into per-family helpers (`ad62a5ce`), derived the plugin dispatch coverage list with an explicit-remap requirement (`262a49d3`), gave the SDK's `StorageUtil` list verbs their own functions and scalar declarations a table (`d43f7328`), shared renderer shader helpers (`242cbb45`, `13e00a24`), deleted dead code and wired the texture deferred-destroy backlog (`e3131f5e`), and cleared clippy `-D warnings` under rustc 1.96 (`80080256`). Water fixtures were frozen for FO3/Oblivion/FO4 and re-frozen for Skyrim (`6af41ce5`), smoke-test coverage/fixtures were enhanced for FO3/FO4 (`613ad312`), and `LTEX.GNAM` grass mapping plus water shader fixes landed (`7996edf6`).
- **Session-close regression catch.** `/session-close`'s ground-truth pass found `cargo test --workspace` red at HEAD for the first time since Session 77's under-reporting bug — two structural guards, both real, both traced to `3ce970a5a`: `player_controller_system` had picked up an undeclared `GlobalTransform` write (`fly_camera_system` now publishes its pose same-frame for interaction/picking/audio/debug-camera consumers, but the write was never added to the system's scheduler-access declaration, which would make the parallel-scheduler's conflict analyzer blind to it), and the save-shape fingerprint guard had gone red because `VisibilityMask::for_legacy_projection`'s logic changed inside a tuple-struct `impl` block the guard's brace-matching sweeps — a scanner false-positive on a type whose actual on-disk shape (a plain `u8` newtype) never moved. Both fixed and verified in `ac1d44f5` (full workspace suite: 8166 passing, 0 failing).

Net: tests +207 (7959 → 8166, 0 failing after the same-session regression catch); Rust LOC +17 070 src / +17 244 total; source files +29 (1093 → 1122 total, 1010 → 1039 outside `tests/`); open issue dirs +30 (4351 → 4381); workspace members unchanged at 33; bench-of-record (`4c9a5b36`) now 277 commits stale (was 189 at Session 85 close, tracked as R6a-stale-22).

---

## Session 85 — "The River Wild": Skyrim's water finds its riverbeds, ground cover reaches its terrain floor, and the 2026-09-14 audit wave closes  (2026-09-13 → 2026-09-15, `56a0ac45..071dfa30`, 52 commits)

Session 84 gave the exterior a sky, and that made the water beneath it the weakest surface on screen. Riverwood's riverbed rendered dry under a concentric moiré sheet. The water plane itself was fine; three independent bugs stacked on top of each other to produce the artefact. At the same time, the 2026-09-14 renderer, scripting and tech-debt audits (published in `08aa8eb5`/`85cb60c6`) turned Session 84's new sky, ground-cover and MQ101 code into a fresh fix tail. The session worked both, and finished the ground-cover credibility track's Step 7 cleanup.

- **WATAL — water placement and currents.** The moiré had three causes, each fixed on its own. Particle billboards' `emitter ^ index` ids collided with a water plane's entity id, so the re-emit index is now keyed by entity and mesh (`b6c9d712`). The shoreline mask read LAND rows north-first, which mirrored every exterior water mask north/south (`09432157`). And water draws used a draw-list position as their SSBO slot, not the compacted `instance_map` slot (`00d4ef5d`). Skyrim mesh water now takes its volume from the authored `bhkSimpleShapePhantom`, so a scaled `water1024` no longer reaches 4 344 units deep where 1 536 were authored (`1cc47a16`). A census showed `XWCU` is an `XWCN`-counted array: REFR entry 0 is the current, and CELL-level `XWCU` carries no velocity. The CELL `water_velocity` path was removed and REFR currents applied (`052c0a39`, `ec9ed852`, `1b861bba`). Data textures now resolve as linear (`60cef1c6`).
- **EXAL ground cover.** Phase 3's always-on tier-3 terrain detail layer landed in `triangle.frag` (#4056, `fd0cd577`). It is keyed on intrinsic ground density rather than draw distance, and `GpuTerrainTile` grew 144 → 160 B for it. The same commit brought LOD tiers 1–2 with a bounded FSR reactive mask that replaces full-strength writes (#4297), blade shaping literals named as uncited constants (#4378), and a deterministic reference-capture harness (`scripts/renderer-eval-groundcover.sh`, with follow-ups through `071dfa30`). Blades had received no sun at all, because directional lights were scaled by the point-light falloff exponent (#4291). The blade buffer is now sized from a Rust mirror, and over-cap chunks are cut nearest-first (#4335, #4338). The tier 1–3 visual acceptance review is still pending.
- **SKYAL.** Weather-driven sky illumination (`dc595f9c`): GGX-prefiltered cube mips for rough reflections, nine-coefficient SH irradiance from the baked sky, weather-driven cloud morphology and a palette-preserving Rayleigh/Mie approximation. Every exterior sky-miss site now goes through one gated cube read (#4292).
- **Renderer audit tail.** Draw sort keys: the glass pipeline axis and the `no_sorter` slot (#4191, #4192). Instance-map scratch reuse (#4193). The key-cached sort proposal was re-measured and rejected again (#4194). The FO4 draw split was re-captured in a single run (#4195). BLAS admission is now decided per mesh (#4196), and texture staging is bounded to 128 MiB sub-batches (#4197). MorphSlot LRU is now stamped from entity liveness (#4294).
- **NIF / material boundary.** Emitter planar angle (#4240); `.bto` LOD materials through the full translation boundary (#4245); texture-set precedence (#4235); flip-controller texture roles (#3901); MSWP swaps merged onto the pre-merge material (#4290); window/eye glass signal (#4391); Skyrim effect-shader `env_map_scale` (#4393); Starfield bound-sphere units (#4394); NIF light direction (#4395). FO4 precombines now draw all three LOD bands, which are disjoint sub-meshes, instead of picking one and dropping 12.45% of baked triangles (#4234, `66fff31b`).
- **Skyrim LE (2011).** Alternate game releases with distinct archive names get their own profiles (`66fff31b`). 32-bit Havok packfiles now parse, and a `SkyrimLE` game variant brings per-block baselines (`fb8173fe`). Packfiles outside Havok 2010's MSVC layout are refused (#4332).
- **Scripting / MQ101.** `.pex` string copies are bounded and script scope is keyed on the empty state (#4317, #4319). Pratt-loop depth is bounded and expressions end at a newline (#4320, #4321). Fragment primitives and the lock ledger were corrected (#4318, #4323, #4328–#4330), along with same-frame hits and lock order (#4324, #4325), `SetInChargen` parameter names (#4322), the cinematic-router predicate (#4333), and `Disable()` persistence across reloads (#4326, #4327).
- **Docs and tooling.** Split-module doc paths re-pointed (#4351–#4354). Disproved SpeedTree claims swept (#4118, #4120). The production-LOC counter is now string-aware (#4336). `GpuTerrainTile` docs corrected (#4337, `de9ff4da`). A Built-in Fixes design doc was added (`1b01ad64`).

Net: tests 7864 → 7959 (+95); Rust LOC outside `tests/` ~570 874 → ~580 128 (+9 254); total `.rs` LOC ~614 100 → ~623 786 (+9 686); source files 1082 → 1093 (+11; 999 → 1010 outside `tests/`); open issue dirs 4228 → 4351 (+123). No bench run: the bench-of-record at `4c9a5b36` is now 189 commits stale. This range adds unmeasured per-frame GPU work: the sky-cube prefilter and SH irradiance passes, tier-3 terrain detail sampling in `triangle.frag`, and sun-lit blades.

---

## Session 84 — "Vanilla Sky": SKYAL gives the sky clouds, ground cover gets its looks, MQ101 gets a fight  (2026-09-12 → 2026-09-13, `e30e9640..673b2145`, 47 commits)

Session 83 left the audit tail near zero and the renderer's image lifecycle unified, which cleared room for visual work the audits never reach. The exterior sky was the clearest gap. Every ray-traced reflection miss and GI escape returned one direction-blind colour, and bloom was multiplying the whole sky by a flat 1.71×. Ground cover had shipped its phases without a visual pass. This session built the sky out as its own abstraction layer, SKYAL. It gave the grass a look-and-feel pass. Every lighting constant was taken from a primary source or explicitly marked as unsourced. Alongside that, MQ101's two remaining runtime gaps (chargen and combat) got minimal vertical slices.

- **SKYAL — sky abstraction layer** (`docs/engine/skyal.md`, `2e31d4dc`). The analytic sky moved into a shared `include/sky.glsl`, verified to match the old output within the noise floor (`b7abdaa5`). Bloom gained a Karis/Jimenez soft-knee bright-pass: a flat 1.71× gain had been flattening the authored zenith gradient and washing the sky toward white (`62a09fd9`). A per-frame sky cubemap bake now feeds `traceReflection` misses and `pathEnvironmentRadiance` (`b54b86b7`, `6db9eac2`), with its own GPU timer bracket `gpu_sky_cube` (`74df367f`). Volumetric clouds are marched into the cube and the visible sky (`c379898f`, `564d0d2f`). Lighting follows Hillaire 2016: two-lobe HG phase, exact hemispheric sky ambient, and octave multiple scattering. Extinction is set to 0.12 m⁻¹, the measured cumulus value; the old value was ~75× too thin. Three diagnoses followed, each proven rather than guessed. Grainy edges were view-step aliasing, fixed with Schneider & Vos's adaptive march (`9ac8a929`). Flat undersides were self-shadow step aliasing, fixed with a geometric light march (`5d5d6ddd`). Striation came from fixed shadow sample distances, fixed with jitter (`fc4600b3`). A wind-axis misread was also fixed (`5317be29`). The unsourced constants (octave falloffs from Skybolt, adopted with the project owner's sign-off) are listed as such in `66e86ce1`.
- **EXAL ground cover visual pass.** Blades glowed because composite added the terrain's GI × albedo on top of their own ambient; blades now write albedo and inherit the ground's GI (`4d54c73a`). A downward TLAS trace per candidate keeps grass off placed geometry such as roads (`c775745b`). Four-blade tufts follow Outerra's density (`fcdf7083`). Blade normals fold per Jahrmann & Wimmer 2017 (`e5f75465`), though no visible difference could be shown at bench distance. Species are now drawn by climate weight through a 256-entry table (`1a7a22cf`). A 184-record census found `GRAS` models are card clumps, and about half aren't grass at all. So blades became the engine's own climate-selected sward, and `GRAS` is reserved for the authored-model tier, §12.12 (`f8a900b3`). A 4× candidate budget raises Skyrim tundra from ~9 to ~36 blades/m² (`673b2145`).
- **MQ101 gameplay.** Chargen-gate effects: `SetInChargen`, `ShowRaceMenu` (auto-accept) and `RequestSave`. Save format moves to v23; fragment coverage 45.9% → 48.4% (`d0dac91b`). A minimal NPC combat AI adds `Faction.SetEnemy`/`Actor.StartCombat` and `npc_combat_ai_system` for Alduin's attack and the keep escape, sharing the player's `HitEvent` damage pipeline (48.4% → 50.0%, `f61ea044`). Still open: `AddRaceSpells` (needs a RACE `SPLO` decoder) and an interactive race menu.
- **Audit-fix tail (43 issues).**
  - Renderer sync: static-batch scratch barrier (#4177), BLAS writes published to the TLAS build (#4179), ground-cover readback barrier (#4181), `pending_uploads` purge on eviction (#4050). `StagingPool` now releases its allocator `Arc` on destroy (#4187); the demo scene tears down cleanly.
  - Save: scripted lock changes persist in a FormID-keyed ledger (#4136), quicksave refused mid cell transition (#4138), session-local continuations dropped (#4139), plus #4140–#4144.
  - ESM: FO4+ `_en` string tables and cp1252 decoding (#4168, #4170), nested-GRUP `group_type` (#4169), terminal text (#4171), TRDA dialogue and localization (#4068, #4072, #4073, #4084).
  - NIF: `NiPixelData` mipmap bounds (#4157, #4165), B-spline rotation normalize guard (#4166), Animation/Particles completeness guards (#4167).
  - Ragdoll access declarations and census fixes (#3964–#3967), renderer doc-rot (#4023–#4049), hazard-window scan (#4021), `capture.sh` readiness gate (#4123), clippy and test sweep (#4130–#4133).

Net: tests 7754 → 7864 (+110); Rust LOC outside `tests/` ~563 207 → ~570 874 (+7 667); total `.rs` LOC ~606 180 → ~614 100 (+7 920); source files 1076 → 1082 (+6); open issue dirs 4219 → 4228 (+9). Bench-of-record `4c9a5b36` is now 136 commits stale; R6a-stale-22 is folded. This range's sky-cube bake, per-pixel cloud march and ground-cover trace are new per-frame GPU work that no bench-of-record run has measured.

---

## Session 83 — "Everything Everywhere All at Once": a 178-issue audit-fix tail, and the GpuImage consolidation that unifies Vulkan's image lifecycle  (2026-09-09 → 2026-09-12, `f39b2f97..d28722fb`, 87 commits)

Session 82 closed with the first trustworthy bench-of-record in 190 commits and its own 76-issue renderer sweep; behind it the 2026-09-11/12 audit-report wave (CHARAL, ESM/plugin, NIF across Oblivion/Skyrim/Starfield/FO4, renderer, physics, UI) still held a long doc-rot and real-defect tail. Session 83 worked that tail to near-zero while, in parallel, finishing a structural cleanup the audits kept surfacing as a symptom rather than naming directly: image lifecycle (staging, views, layouts, destroy) was hand-rolled per pass across a dozen renderer files, and it finally got one shared type.

- **Audit-fix tail (178 issues closed)** — CHARAL doc-rot + test-coverage sweep from the 2026-09-11 report (#4094–#4109, 14 issues); real ESM/plugin defects (terrain texture-layer loss and DIAL remap, #4078/#4079; TPLT dual-chain resolution for creature ActorValues/race/factions/AI packages, #4091–#4093; embedded-FormID remap guard inversion, #4069–#4071; CLMT.WLST weather FormID remap, #4066; SCRI global-space remap, #4067); NIF audit findings across four batches (#4148–#4164, ~17 issues) plus Oblivion (#4257–#4265), Skyrim (#4249–#4252), and Starfield/CDB (#4270–#4276) sweeps; renderer doc-rot and hygiene (#4020–#4051 nine-issue sweep, #3830–#3847, #3929–#4015); a real BGSM greyscale-palette shader fix (#3927 — a `mix()` blend replaced by a direct palette-row read, which had collapsed 9 authored brick-material variants onto one color); and a collider AABB-centre containment fix extended from Y to X/Z (#3973).
- **GpuImage consolidation** — a new `GpuImage` type (the image-side analogue of `GpuBuffer`) absorbs image + view + memory + layout tracking. Migrated onto it over 14 commits: TAA/SVGF history slots, bloom mip images, both caustic passes, exposure, SSAO, GBuffer attachments, composite HDR/scene images, placeholder 1×1s, groundcover-bench and frame-upscaler outputs, and `context/helpers.rs`'s depth resources — collapsing a duplicate view along the way in `water_caustic.rs`.
- **Large-file decomposition** — `texture_registry.rs` split by lifecycle phase (#3737), `extensions.rs` split into eight modules (#3843), `boot.rs` split into `boot/`, `load_nif_bytes_with_skeleton` and `asset_provider/material.rs`'s merge decomposed in place, the three NIF satellite walkers pulled out of `walk/mod.rs`; plus dead-code removal (`AnimationController`, 454 LOC with no consumer, #3886) and a 106-arm FourCC→FormType match collapsed to a table.
- **Housekeeping** — `_audit-validate.sh` clean (0 stale path refs); the esm-deep audit bundle published (25 issues) and 30 stale audit-doc path refs repointed at the 2026-09-09 split targets; audit-skill SKILL.md docs updated across multiple commands.

Net: tests 7602 → 7754 (+152); Rust `src/` LOC ~556 183 → ~563 207 (+7 024); total `.rs` LOC ~598 070 → ~606 180 (+8 110); source files 1037 → 1076 (+39, 955→993 outside `tests/`); open issue dirs 3968 → 4219 (+251). Bench-of-record `4c9a5b36` is now 88 commits stale (**R6a-stale-22** filed) — harness byte-stability is confirmed, so a re-run remains valid, but it hasn't happened, and #3902's new secondary-ray texture compositing in `ray_hit.glsl` is the one real per-frame-cost addition this range made that the live bench doesn't cover.

---

## Session 82 — "Blow-Up": the audit wave lands, and the first trustworthy bench in 190 commits  (2026-09-07 → 2026-09-09, `e6282349..4c9a5b36`, 70 commits)

Session 81 filed 76 renderer issues in a single sweep and, almost
incidentally, corrected two claims about the bench harness itself
(#4024/#4025) — the stamp that says which code produced a table, and the
ROADMAP sentence that had asserted harness byte-stability twice while three
commits sat against it. This session closed the wave and then spent the
corrected tooling: the first bench-of-record refresh in 190 commits, on a
machine with a GPU, with a same-machine control at the session's own start
commit. Like the photographer enlarging his negative, the closer look is what
made two regressions visible — neither of which any test can see.

- **Renderer audit-wave closeout** — ~40 `Fix` commits against the
  #3976–#4051 sweep. Real behaviour: the TAA/SVGF permanent-failure latches
  made reachable (#3981), the specular-AA filter hoisted out of the per-light
  loop into uniform control flow (#3983), the anisotropic GGX tangent frame
  guarded against a collapsed Gram-Schmidt projection (#3984), the DoF camera
  rebased before lens jitter (#4002), the TAA-failure composite rebind
  deferred past the all-slots fence (#4006), and a live SVGF recovery window
  allowed to outrank the camera-static alpha drop (#3995). Accounting: every
  render-extent pass billed to the BLAS reservation (#3992), and the composite
  HDR pair, depth attachments and cluster light-index buffers ledgered
  (#3993). The sweep also retracted two findings that a stale skill claim had
  manufactured (#3996).
- **Reversed-Z** — `c8ac5328` (#3308) implements the convention behind a
  single depth-mapping authority, with the depth gate made readable from both
  sides (#3571). ROADMAP had scoped this as a multi-session effort touching
  eight Gamebryo compare-op mappings, six shaders and the vendored FSR3 shim.
- **ECS / scheduler** — declaration completeness now checked on the parallel
  systems, where it is load-bearing (#4064); two exclusives declare what they
  actually acquire (#3951); transform propagation seeds only the shallowest
  dirty entities (#4060) and stops marking parents dirty to read them (#4062).
- **Scripting, per-game, NIF** — PEX panic net widened to the whole sequence
  (#3948), the debug-line table indexed once instead of rescanned per function
  (#3938), Oblivion's parse rate re-measured against the corpus its row counts
  (#3925), a present-only archive tier for Skyrim AE / Oblivion DLC (#3924),
  the FO4 Commonwealth LAND crack confirmed vanilla and pinned (#3306), and
  the `.uvd` envelope re-derived against the full 1413-file corpus (#3810).
- **Gameplay runtime** — Lock/SetLockLevel effects so a locked door is not a
  one-way door (#3159), actor package/seat state carried across ordinary
  stream-tile eviction (#3299), and m47-triggers' recognition count made a
  hard gate (#3160).
- **WATAL W1 — character water traversal closed** (`4c9a5b36`). Driving the
  real KCC capsule through W0's frozen water found four defects a fly-camera
  gate structurally could not: "swim down" did not exist (the buoyancy spring
  cancelled the pitched swim input ~23 BU below its neutral point), an upward
  swim launched the capsule out of the lake, a swimmer brushing the bed read
  `grounded`, and the exit frame handed the spring's velocity to gravity. Each
  is fixed against OpenMW's movement solver as the cited reference and pinned
  by a helper the suite can reach. The new gate SKIPs Skyrim rather than
  weakening its route — that water body has no capsule-traversable shore, and
  the one bank that exists wedges the controller (measured, and recorded in
  the fixture for the next attempt).
- **Bench-of-record refreshed** — 75 runs at `4c9a5b36`, zero rejections, all
  state-hash gates passing, GPU documented near-idle. R6a-stale-21 resolved
  after 190 commits. A 30-run same-machine control at `e6282349` then turned
  two ambiguities into measurements: the FO4 Dugout Inn frame time regressed
  ~10% inside this range (99.1 → 90.0 FPS, control vs HEAD, same harness and
  hardware), and the engine now SIGSEGVs at process teardown on 75/75 runs
  where the control crashes on 0/30 — preceded by the "GPU allocator has N
  outstanding references" log that #927's own test comment names as the
  regression signal. The refresh does not answer R6a-stale-21's ground-cover
  question: every scene in the matrix is an interior, so that stratum never
  engages.

Net: tests 7440 → **7602** (+162, 0 failing); Rust `src/` LOC ~544 825 →
**~556 183**; total `.rs` LOC ~585 913 → **~598 070**; source files 1034 →
1037. Bench-of-record moved `2da754e7` → `4c9a5b36` (190 commits), archived at
`docs/audits/BENCH_stepped-camera_4c9a5b36.tsv`, with the control at
`docs/audits/BENCH_control_e6282349_vs_4c9a5b36.tsv`.

## Session 81 — "Rashomon": a 24-report audit wave, and the discovery that yesterday's fixes were half-done  (2026-09-04 → 2026-09-07, `07db6639..043dbbb9`, 118 commits)

The session ran the audit suite far wider than usual — 24 reports across four
days, including the first full 23-dimension renderer sweep since 2026-08-30 —
and the pattern that came back was not old rot. It was recent fixes that had
solved the half of their problem a test could see. Three of the four most severe
renderer findings are follow-ups to commits landed the day before. The session's
signature is convergence: four dimensions independently reached the same VRAM
reservation, two reached the same inert accessor, two reached the same skin/BLAS
chain from opposite ends.

- **Audit wave** — 24 reports: renderer ×4, safety ×2, physics ×2, per-game ×8
  (FNV, FO3, FO4 ×2, Oblivion, Skyrim, Starfield ×2), plus concurrency, ESM,
  NIF, NIFAL, performance, scripting, tech-debt and legacy-compat. The renderer
  sweep alone filed 76 issues (#3976–#4051, 1 CRITICAL / 2 HIGH / 17 MEDIUM).
- **Correctness sweep** — 98 `Fix` commits closing ~119 issue references across
  scripting, physics, per-game compat, NIF and the renderer.
- **Half-done-fix cluster** — #3976 (CRITICAL): `709de0e6`'s `bind_inverses`
  requeue fixed the bookkeeping but still let the same frame build a skinned
  BLAS from never-written device memory; fixed in `043dbbb9`. Filed alongside:
  `fa5c4191`'s VRAM reservation covers 3 of 11 screen-scaled passes and excludes
  the default upscaler (#3992/#3988/#4011), and its resident-vs-paper BLAS
  accounting is inert because the callee re-gates on the paper figure
  (#3994/#3979).
- **EXAL ground cover** — the §11.1 blocking bench answered (#4052, settled
  *re-sample* at 0.0018 ns/vertex-sample), then Phases 1, 2, 5, 6 and 7 landed
  (#4054, #4055, #3807, #4057, #4058). Phase 3 (#4056) proposed; Phase 4 gated
  on demonstrated need. Nine ground-cover shaders now exist.
- **Audit instrument repaired** — seven findings are stale premises inside the
  audit skills themselves. One (#3833's premise) had produced the *same false
  finding* in two consecutive sweeps before being closed as "nothing to fix";
  another structurally hid the sixth `GpuInstance` mirror for 13 days.

Net: tests 7185 → **7440** (+255); Rust LOC ~527k → **545k** src, ~563k →
**586k** total; files 979 → 1034. Bench-of-record unchanged and now 119 commits
stale.

---

## Session 80 — "The Point!": Claude finally gets its GPU refresh, and the benchmark learns not to answer the door  (2026-09-03, `ad6e0787..2da754e7`, 27 commits)

Claude had spent 1,059 commits insisting this was the point I absolutely
needed to take, with the tenacity of a benchmark tracker that had achieved
sentience. Fine: it got the point. More annoyingly, it was right—the first two
refresh attempts exposed a real integrity hole before the third produced a
publishable record.

- **Renderer/performance tail** — the post-close issue sweep tightened the
  paths this benchmark was meant to measure: NIF imports gained allocation
  coverage, deduplication and parallel mesh conversion; interior reference
  transitions became budgeted; skin palette uploads, BLAS rebuilds and depth
  history copies gained dirty/threshold gates; TLAS ordering and opaque sort
  keys became stable; terrain uploads became incremental; and the renderer
  gained raster-population/command telemetry. The texture-upscaling tool also
  landed before the refresh, making the 1,059-commit-old numbers especially
  unfit to keep quoting.
- **The benchmark gate caught an actual escaped workload** — attempt one let
  MedTek activate a door during `fsr-native-aa`; attempt two did the same to
  Prospector during Performance. Both runs correctly failed because their
  entity/TLAS/state hashes changed from the intended interior to exterior
  streaming. The culprit was mundane and nasty: every matrix process created
  a focus-stealing window, and finite named benchmarks still accepted live
  keyboard and mouse events.
- **Input ownership fixed (`2da754e7`)** — finite named runs now quarantine
  gameplay input until the benchmark summary is printed, while lifecycle and
  rendering events continue normally. `--bench-hold` releases the boundary
  after the summary, preserving its interactive diagnostic contract. The
  focused test and all **1,910** `byroredux` binary tests pass.
- **Official refresh complete** — the rebuilt `2da754e7` release ran all five
  scenes × five configs × three repetitions of 300 frames: **75/75 accepted**,
  with every per-scene/config state fingerprint stable. FSR Quality remains a
  net win everywhere (+6% to +42% versus native TAA); Performance reaches
  +27% to +50%; Native AA loses 2% to 15%, exactly the expected cost shape for
  reconstruction without a render-resolution reduction. Raw rows are archived
  at `docs/audits/BENCH_stepped-camera_2da754e7.tsv`.

Net: R6a-stale-20 closed; bench-of-record advanced from `34074b93`
(2026-08-14, 1,059 commits stale) to `2da754e7` (2026-09-03); one benchmark
integrity bug fixed before the replacement numbers were published.

---

## Session 79 — "Source Code": the /goal fix-issue loop run to convergence — a ~130-issue correctness sweep and a fully-green lock-order CI gate  (2026-09-02 → 2026-09-03, `34951bf6..4d78dce6`, 101 commits)

This session ran the standing `/goal` directive ("fix all github issues
directly committing to main, one at a time") to its natural conclusion
across several context compactions — a long, methodical sweep through the
open-issue backlog rather than a single feature push. 158 issues closed in
this range; the traceability audit's zero-citation set (50 of 158) checked
out clean — every one already carries a "Fixed in `<hash>`" close comment
naming its actual landing commit, just outside this session's own commit
range.

- **NIF/ESM parser correctness** (the largest bucket) — Oblivion DLC
  archive-gate widening (#3712) and drift-detector allowlist repair
  (#3711); corrupt-but-recoverable zlib LAND trailers (#3720, ported to
  `inflate_bounded` at #3812); nested-GRUP content-end clamping and
  unrouted-GRUP skip telemetry (#3721/#3722); Skyrim AMMO/BOOK `DATA`
  layout fixes and seven length-guarded item sub-records
  (#3723/#3716/#3724); REFR persistent/temporary group membership
  (#3728); `NiDynamicEffect` pre-4.0.0.2 field group, `bhk*Constraint`
  drift-telemetry, `bhkPrismaticConstraint` decode +
  `BhkBreakableConstraint` geometry retention (#3717/#3713/#3792);
  `NiAlphaProperty` No Sorter bit, SOUN Loop flag, Oblivion RDMD/Skyrim
  RDMO target-type confirmation (#3797/#3775/#3811); `TexDesc`
  version-gate correction (#2565); and a run of "parsed but never
  wired, undocumented" deferral-doc corrections (SBSP/ROAD #3619, BGSM
  `apply_mode` #3625, the nonexistent EGT compositor claim #3544,
  `DecalData` #3638, BGSM `distance_field_alpha_texture` #2642) —
  several caught the deferral note itself pointing at a wrong or
  nonexistent milestone.
- **NIFAL canonical-boundary + material correctness** —
  `specular_authored` threaded from NIF import through
  `ImportedMaterial`/`Material` so `resolve_pbr`'s classifier backstop
  stops hardcoding `false` — a save-format major-version bump to v21
  (#2573); MSWP per-shape swap's later-wins semantics fixed to compare
  against the fixed source instead of the running output (#3242); a
  duplicated 3ds-Max exporter-artifact light de-dup (#3557);
  `tex.missing`/`tex.loaded`'s own diagnostic bucketing normalized
  after verifying the real texture cache was already correct (#3558).
- **ECS/concurrency — the lock-order CI gate** — a run of
  lock-acquisition-order hygiene fixes (#3695–3698, #3680, #3249,
  #3251) capped by hoisting `LocalBound`/`WorldBound` above the
  `PhysicsWorld` guard in ragdoll writeback (#3655). Verifying that fix
  under `BYRO_LOCK_ORDER_CHECK=1` surfaced that CI's dedicated
  lock-order-check job was fully red — 26 tests failing across four
  distinct cross-thread ABBA cycle families, none caused by this
  session. Traced and closed all four (a `Transform`/`GlobalTransform`
  ordering outlier in `capture_spatial_snapshot`, two
  resolver-vs-storage order reversals in the actor-value/faction-
  reputation write-apply paths, and a same-thread test-hygiene bug —
  un-dropped resource guards spanning three `World` instances in one
  test), plus a self-inflicted perf-test assertion that failed the
  gate on its own account regardless of any real cycle.
  `BYRO_LOCK_ORDER_CHECK=1 cargo test --workspace` went from 26
  failures to **97/97 binaries green** (#3819).
- **Physics / animation / audio** — the current-volume containment
  test now reads the collider AABB centre, matching the surface-branch
  fix #2887 already made 26 lines away (#3490); animation single-layer
  short-circuit (#3706); audio queue drained in place instead of
  stranding heap capacity every tick (#3521); `OffsetMap` bisection
  replaces a linear scan (#2668); root-motion zero-motion overwrite
  fix, embedded-clip registration dedup, B-spline dequantised-sample
  finite-guard (#3707/#3764/#3765).
- **Renderer / GPU** — scratch-telemetry coverage (#3693/#3694),
  texture registry's per-handle `HashMap`s moved to dense
  `TextureEntry` fields (#3682), volumetrics skip-clear latch
  unification (#3685), `PackedStorage` in-place compaction (#3689),
  cinematic-retention hoisting + per-cell scoping (#3690/#3254),
  morph-weight in-place staging (#3687), camera-UBO GLSL lockstep +
  `between_frames` CPU-timing accounting (#3684/#3674/#3692),
  shader-constant consolidation for blue-noise ranks and water
  RT-reach budgets (#3742/#3745), `GpuLight` Rust↔GLSL lockstep pin
  (#3763), and the weather/volumetric-fog build-out's continuation
  (rain/snow surface state).
- **Scripting / save / tech-debt** — `PlayerEntity` renamed to
  `PapyrusPlayerEntity` to disambiguate from the ECS-native type
  (#3710), `MeleeState` split off `CombatState` (#3709),
  `decompile_script`'s auto-state match made case-insensitive (#3786),
  `Effect::Conditional` recursion-depth cap (#3279); a housekeeping
  pass deleted 98 throwaway `_tmp_*` example scripts and made the
  convention self-enforcing (#3746 + companions), removed two dead
  NPC-spawn compatibility shims (#3747), and gave every `#[ignore]`'d
  test a machine-readable reason (#3749).

Net: tests 7001 → 7185 (+184); Rust src LOC ~527,686 → 527,043 (-643,
net of a 98-file `_tmp_*` scratch-example cleanup outweighing
additions); source files 999 → 902 outside `tests/` dirs; open issue
dirs 3690 → 3697 (+7); workspace members unchanged at 33.
Bench-of-record `34074b93` is now 1059 commits stale (over 35× the
30-commit gate) — still no GPU in this environment to refresh it; this
session's range is not hot-path-quiet (touched
`triangle.frag`/`water.frag`/`volumetrics_inject.comp` among others) —
see the R6a-stale-20 fold in ROADMAP.

---

## Session 78 — "Twister": weather/fog build-out, SDK dispatch continued, and a 40-issue correctness tail  (2026-09-01 → 2026-09-02, `14ab665d..cd316a56`, 36 commits)

Three Claude Code threads ran against the same shared working directory at
once this session — a weather/volumetric-fog feature build-out, a
continuation of the SDK v0.1 dispatch layer, and a series of `/fix-issue`
correctness batches — which produced the session's own most notable finding:
four correctness fixes (#3702/#3703/#3704, and part of the #3703 test) landed
inside the weather thread's own commits rather than their own, because that
thread's `git commit` staged the whole dirty working tree while the
correctness fixes were sitting uncommitted alongside it. All are verified
correct and covered by their regression tests at HEAD; each was closed with a
comment naming its actual landing commit rather than a history rewrite —
interactive rebase isn't available in this environment, and rewriting a
concurrent session's live commits is not a risk worth taking to tidy
attribution.

- **Weather & volumetric fog** — `WeatherSkyState` grew stars color, wind
  speed, and authored wind direction (falling back to the existing
  deterministic worldspace default only when a WTHR record doesn't author
  one); fog volume profiles gained oil-fire and nuclear-explosion dynamics;
  `volumetrics_inject.comp` and `composite.frag` were extended for the new
  precipitation/wind/time-of-day parameters (`d924bf81`, `140d8bad`,
  `dcdad31a`, `603006a4`, `27a04436`, `c1fdf662`, `cd316a56`).
- **SDK v0.1 dispatch, continued** — engine-owned self provider receivers,
  typed object receivers, receiver-expression evaluation, entity-handle
  comparison, and loaded-plugin-count aliases now dispatch natively; a
  save-format version bump covers the newly-computed provider receivers;
  compatibility-route inventory and hand-off docs updated in step.
- **Correctness tail (40 issues across 11 `/fix-issue` batches)** —
  runtime-audit baseline/gate contract repair (#3550/3552-3556), NIF
  version-gating + POM LOD + shader-contract hardening (#3621-3624), particle
  greyscale LUT carried through the NIFAL boundary + sRGB swapchain warning
  (#3590/3594/3595), `NiPSys*Ctlr` version gating + tangent producer parity
  (#3174/3176/3177/3432), `NiControllerSequence` defaults +
  `BSDistantObjectExtraData`/`BSFaceGenNiNode` dispatch (#3437/3461/3464/
  3476), `material.rs` test split + `GpuMaterial` docstring fixes
  (#2257/2491/2572), parallax height/pass resolution moved to the
  parser→Material boundary (#3073), `Effect::Enable` counterpart + perks
  allowlist + discovery-based save-scan roots (#3489/3491/3497/3500), and an
  animation-system pair of batches: quantized material dedup + FSR bloom
  barrier verification + `draw_frame` split into phase helpers
  (#3246/3247/3282); RTTI restoration for 3 FNV float controllers + culled-
  shape visibility import + FxHash'd animation hot path + `AnimationLayer`
  blend-in zero-weight fix (#3327/3640/3677/3701); and a non-playing layer's
  stalled blend-out timer + the `AnimationStack` root-motion path's
  absolute-vs-delta bug + a multi-period text-key drop + LRU eviction now
  biased away from clip-carrying cache entries (#3702/3703/3704/3705).
- **Traceability tooling** — `scripts/check-acceptance-coverage.py`
  generalizes the existing citation audit to catch a closed issue whose
  acceptance criteria outrun its citing commits (the shape that let
  #2372/EX-16 close twice on false premises); a live run over 3451 closed
  issues flagged 30 under-cited among the 33 carrying a recognized criteria
  heading.
- **Renderer + launcher** — point/spot light range now derives from one
  shared multiplier instead of two independently-drifting constants
  (`ae71ace9`); the launcher's X11 support landed and its README status line
  moved from "in progress" to "available".

Net: tests 6905 → 7001 (+96); Rust src LOC ~520,455 → ~527,686 (+7231);
source files 993 → 999 outside `tests/` dirs; open issue dirs 3679 → 3690
(+11); workspace members unchanged at 33. Bench-of-record `34074b93` is now
957 commits stale — still no GPU in this environment to refresh it.

---

## Session 77 — "The Wizard of Oz": SDK v0.1 native dispatch, a launcher front end, and the EX-16 epic's honest close  (2026-08-29 → 2026-09-01, `81a74add..58f3d442`, 252 commits)

The prior session unblocked Starfield CDB and closed 127 audit findings; this
one turned outward instead of inward, building the two things a mod author or
a non-developer actually touches: a stable typed surface to script against
(the SDK), and a front door to launch the engine without a CLI (the
launcher). Both grew from stubs to load-bearing in one session, alongside a
tail of correctness fixes and an honest, overdue audit of a 2026-06 epic that
had been closed twice on false premises.

- **`byroredux-sdk` v0.1 — native dispatch layer** — the session's bulk (~180
  commits). A typed provider-call boundary now runs Papyrus and legacy
  ObScript extender calls (StorageUtil, JContainers, ModEvent, native SKSE
  content/dependency queries, Game form lookup, UI menu-state, input
  mappings) natively instead of through the old compatibility-shim
  classification — each landing paired with a docs commit recording the
  engine-service mapping (`docs/engine/sdk-v0.1-development-plan.md`) and a
  regression test. Session closed with a hand-off doc
  (`docs/engine/sdk-v0.1-next-action-plan.md`) rather than a finished v0.1:
  file-backed/object-scoped StorageUtil, cross-mod shared state, and
  JContainers JDB/path/JSON/Lua remain explicitly out of scope.
- **Launcher front end (P1–P3)** — `crates/boot-request` (the boot contract,
  16 tests) + `crates/game-detect` (Steam discovery/validation, 38 tests) +
  `tools/byro-detect` land P1; `tools/byro-launcher` (eframe/glow) ships a
  Library/Play/Details UI that supervises the engine and renders all six
  detected games under a virtual display for P2; P3 moves the settings model
  into `crates/core/src/settings/`, persistence into the new
  `crates/settings-io`, and adds a Settings screen with presets and a GPU
  pre-flight (32 more tests). Non-Steam probes (Windows registry, GOG) stay
  design-only — no API to exercise them from this box.
- **Correctness tail** — cross-tile NAVM path connectivity via geometric
  vertex-matching (#3802), Havok packfile container + `.uvd` envelope field
  triage (#3809/#3810, research spikes, still open), Oblivion PGRD pathgrid
  parsing (#3598), a `cell.owners` debug command for REGN/NAVM/audio/AI
  ownership (#3805), a point/spot light-disk-radius fix that had been
  re-deriving from the 2×-inflated cull radius instead of the CPU's
  canonical source radius (#3575), a parallax-map bindless-index bit mask
  that could sample wildly out of bounds (#3530), and green `cargo clippy
  --workspace -- -D warnings` (#3525).
- **EX-16 epic closed honestly** — audited #2372's 6 acceptance criteria
  against real code rather than trusting its "closed" state: 0 of 6 were
  actually done. Split into 6 individually-scoped, individually-assessed
  sub-issues (#3801–#3806) and closed as superseded, following up on the
  prior-session finding that #2369 had been auto-closed by GitHub's keyword
  scanner off a commit that fixed only one slice.
- **~40-commit doc-rot batch** — nif-parser.md coverage table, nifal.md BGEM
  glass-overlay role, shader-pipeline.md submission order, save-load-
  roundtrip.md reconciler count, ui.md API/module-map drift, and 9 more.
- **Session-close ritual hygiene** — two real regressions the session's own
  commits never surfaced were caught here: a compat-command test still
  asserted the pre-session `Mapped` disposition for `StorageUtil.GetIntValue`
  after the SDK work legitimately promoted it to `Native`, and the new
  `StudioSession` editor-mode resource had no `NOT_SAVED_BY_DESIGN` entry,
  tripping the save-registry completeness guard. Also caught: the ritual's
  own `cargo test --workspace` repro command silently under-reports by
  thousands of tests without `--no-fail-fast` (now fixed in the skill); 5
  stale doc-path references (`settings.rs` → `settings/`, crate count 25→28);
  95 zero-citation closed issues, all already properly comment-documented;
  3 orphan-referenced issues genuinely fixed without a closing keyword, now
  closed (#3776, #3780, #3786).

Net: tests 6326 → **6905** (+579), Rust `src/` LOC ~457 475 → **~520 455**
(+62 980), workspace members 28 → **33** (+5: `boot-request`, `game-detect`,
`settings-io`, `byro-detect`, `byro-launcher`). Bench-of-record unchanged at
`34074b93`, now 914 commits stale — this session's hot-path touches were
correctness fixes, not new architecture (see R6a-stale-20).

Measurement note (added Session 78): the opening 6326 was re-measured at
`81a74add` with the corrected `--no-fail-fast` command and reproduced
*exactly*, so all +579 are genuinely new tests and none were recovered by the
counting fix. `--no-fail-fast` only changes the total when a test binary
actually fails — that tree had zero failures, which is why the two commands
agreed there and diverged by ~5 000 mid-session. Every "Net: tests A → B" line
before this entry was measured with the old command, so any session whose
measurement run happened to hit a failing binary is under-reported by an
unknown amount. Those figures are left as recorded; this note marks where the
measurement changed rather than restating history.

---

## Session 76 — "The Da Vinci Code": Audit-bundle closeout: 127 issues, corpus gates tripled, CDB Phase 2 unblocked  (2026-08-29, `e350b7ab..f3f6b60c`, 34 commits)

Session 75 ended by filing 139 issues from a 25-audit comprehensive sweep.
This session spent itself closing them — 127 issues, almost all in four-issue
batches. Two pieces of groundwork came out of the fixing rather than the
filing, and both were found the same way: by checking a premise instead of
inheriting it. The NIF corpus gates turned out to be measuring a third of what
they claimed, and the Starfield CDB's material vocabulary — blocked for
multiple sessions on "nobody has written this down" — was cracked in an
afternoon once someone actually ran the probes.

- **NIF corpus gates** — the parse-rate gates walked 34.8% of FO76, 70.8% of
  FO4 and 74.1% of Starfield, and Skyrim SE omitted 715 Creation Club /
  Anniversary NIFs (#3369, #3466). All four now cover their full official
  corpora: **603 207 NIFs across seven games, up from 184 886**. #3369's
  suggested fix would have broken two sibling harnesses — `open_all_mesh_archives`
  drops the whole game on a missing archive, and the baseline harnesses compare
  absolute counts — so account-varying content got its own present-only tier
  (`Game::optional_mesh_archives`) consumed by the rate-based gate alone.
  Widening immediately surfaced a truncation tail no gate could see: FO76
  `GeneratedMeshes02` is **0.00% clean**, `01` is 95.03%, both fully
  recoverable and therefore invisible to the assertion that actually gates.
  Three archives the issue named carry zero NIFs and were dropped on
  measurement, not assumption.
- **Starfield CDB Phase 2 (#3398)** — the blocker was knowledge, not code:
  which class carries a texture path, and how a material keys to the path a NIF
  names, existed nowhere in this repo or in the Gibbed reference. The RE spike
  answered both. `CompiledDB.HashMap` is a 48 749-entry `BSResource::ID → u64`
  index; the hash is reflected CRC-32 (poly `0xEDB88320`) with **init 0 and no
  final XOR**, over the lowercased backslash path with directory and stem
  hashed separately — 98.3% match on real NIF-named paths, against a control
  that matches 0/3084. `BSResource::ID`'s decoded field labels are rotated
  relative to their contents, and the layout check turned up a live `XMCOLOR`
  field-offset defect on the side. The real remaining blocker is the 9.19 GB
  parse, not the vocabulary.
- **Animation runtime** — `App::resumed`'s `dt == 0` priming tick fired every
  text key of every looping clip in the scene, into a consumer that writes
  `QuestStageState` (#3470); the blend pass never re-applied the weight pass's
  empty-key filter, blending a bone at scale 1 to exactly 2.0 (#3471); the
  pre-10.1.0.104 `NiSequence` prologue dropped both its Text Keys ref and
  `ControlledBlock`'s Target Name, so that band lost every channel binding, not
  just its text events (#3468).
- **Renderer + perf** — per-skinned-draw `vkGetBufferDeviceAddress` cached on
  the slot, `draw.rs` now free of the call entirely (#3469); the resumable
  geometry rebuild got the timer its own constant's "pending live tuning" doc
  depends on, plus the bench matrix's first exterior scene (#3467a — the
  constant itself is deliberately unchanged, since re-picking it needs a GPU
  run); reversed-Z payoff measured end-to-end (#3308).
- **Scripting / ECS** — the quest-advance sink invariant made structural across
  all six writers rather than patched at the one that broke it (#3277);
  `Disable()` given an alias-aware receiver and its first runtime consumer,
  gated at spawn so one check covers visibility, collision and interaction
  (#3278); NAVM waypoint caches invalidated on tile residency change (#3256);
  `settings_io` routed through the save crate's atomic-write dance instead of
  its own fsync-less write-then-rename (#3472).
- **Tooling** — `check-issue-traceability.sh --window` was losing citations to
  SIGPIPE under `pipefail`: `rg --quiet` exits on first match, the `printf`
  feeding it dies 141, and `pipefail` calls that "no citation" (#3538, filed
  last window at a 38% false-positive rate). Size-dependent, so its two-line
  self-test never reached it. The 32%/38% uncited figures quoted in ROADMAP and
  in #3218's commit message both came from that path.

Net: tests 6142 → 6326 (+184); Rust `src/` LOC +12 614; NIF sweep corpus
184 886 → 603 207 (3.3×). Audit-bundle closeout — no milestone churn.

## Session 75 — "Spotlight": Comprehensive audit suite, 139 issues filed, and a per-game correctness sweep  (2026-08-28, `4d3f9761..d5a8c36c`, 68 commits)

The session's spine is a full `/audit-suite --preset comprehensive` run —
25 audits, 34 reports, 143 findings — bracketed by the fix work it fed on
either side. Ahead of the suite, a per-game correctness push closed the
FNV and Skyrim audit backlogs; behind it, four `/fix-issue` batches took
the highest-signal findings straight back into the tree. Net effect: the
audit surface caught up with two weeks of code, and the tracker now holds
a measured, deduplicated backlog instead of an inferred one.

- **Comprehensive audit suite** (`c6c8ba55`, `558af58c`, 34 reports under
  `docs/audits/`) — every subsystem, every per-game arm, plus the runtime
  telemetry diff. 143 findings: 0 CRITICAL, 21 HIGH. Four recurring defect
  *classes* mattered more than any single finding: unbounded
  validate-then-don't-enforce decompression at three separate entry points
  (#3399/#3410/#3512), gender-variant data parsed and dropped at the
  consumer (#3416/#3418/#3408), texture addressing broken in two opposite
  directions (#3516/#3507), and a fix→issue traceability gate that only
  checks one direction (#3425).
- **Per-game correctness — Skyrim + FNV** (#3355/#3356/#3357/#3358/#3359/
  #3360/#3361/#3362/#3363, #3313–#3322) — SSE `SkinPartition` triangles are
  global indices (17.6% of skinned triangles were being dropped), `INAM` is
  an array not a scalar (61% of outfit items silently lost), an ARMO
  contributes every race-matching ARMA rather than the first, the ice
  classifier arm was exactly inverted, and REFR tombstones now remove the
  placement wherever it lives.
- **CHARAL + ESM records** (#3171/#3172, #3381/#3382/#3383/#3384, #3300,
  #3324/#3325) — `TPLT` "Use Stats" now resolves for every stat model rather
  than auto-calc alone; a failed plugin parse no longer erases the load
  order's character rules; WEAP `VATS` and the `WMI1` faction→reputation
  edge are decoded; NAVM door/cover/grid landed.
- **Starfield + NIF parser** (#3391–#3397, #2550, #2345, #2361, #2097) —
  char-boundary slicing fixed in `canonical_mesh_path` and two source-order
  pins, the LZ4 panic guard made reachable, `hkSubPartData` decoded instead
  of skipped, and the pre-10.1.0.106 `NiSequence`/`ControlledBlock` layout
  implemented.
- **Renderer + exterior** (#3323, #3321, #2766/#2768/#2769/#2771, #3385,
  #3372/#3373) — the live exterior sky now transmits through interior
  window portals, FNV/FO3 distant-object LOD is consumed, and the
  distant-LOD archive-presence probe is memoised.
- **Audit-suite closeout batches** (`5c8a1581`, `b4c0fde3`, `83a81da8`,
  `d5a8c36c`) — 15 findings fixed across four batches. The HIGH of the set
  is #3458: Skyrim's `SLSF2_Soft_Lighting` gate crossed the NIFAL boundary
  without its slot-2 mask on 50.3% of vanilla soft-lighting properties —
  every FaceGen head and skin-tinted body — and the shader substituted an
  unauthored `vec3(1.0)`. Resolved at the boundary by letting slot 2 fill
  both `Tint` and `LightingMask`, which is what the wire format
  multiplexes. Also #3459 (glass pivots routed through `shader_constants`,
  SPIR-V byte-identical), #3460 (duplicate lighting gates removed; save
  shape baseline updated without a `FORMAT_MAJOR` bump), and #3423
  (`combat.approach` now rejects occluded ring candidates).
- **Audit infrastructure** (#3218, #3041, #3175/#2574, #3288, #2587/#2347,
  #3456, #3422, #3424, #3457) — close-time citation audit added, the
  parse-rate gate walks every mesh-bearing archive, per-block baselines
  re-keyed on wire RTTI, and four audit skills corrected against code they
  had drifted from. The citation audit's first real run immediately found a
  defect in itself (#3538) — see Known Issues.

Net: tests 5996 → **6142** (+146), non-test LOC ~436 665 → **444 861**
(+8 196), 103 issues closed by commit keyword, 139 new issues filed
(#3399–#3537). No milestone churn — this was an audit-and-closeout session.

---

## Session 74 — "The Matrix": Renderer-independent SDK, ECS concurrency-declaration sweep, terrain-seam closeout, and a 27-issue doc-rot batch  (2026-08-26, `21a840d5..2bcaf1cc`, 47 commits)

A broad, multi-arc session bridging several tracks that had been queued
since Session 73: a new renderer-independent SDK crate for external
tooling, the continuation of the M27 scheduler declared-access sweep across
~20 more ECS/physics systems, closeout of the EX-10/11 terrain-seam item
(with two new findings spun off), one real code fix to FNV's ESM index,
and a large batch of stale-doc-comment repairs surfaced by recent audit
passes — this session's own 27-issue slice plus three smaller doc-rot
batches merged in via PR.

- **`byroredux-sdk` crate** (`21a840d5`) — a new renderer-independent
  `studio` module: asset bounds, session management, and a command
  protocol for external tools to manipulate a loaded scene. `studio_host.rs`
  adapts the ECS to this protocol (scene-object listing, transform edits);
  the debug UI gained a Studio panel for object manipulation and material
  editing; scene loading now accepts SDK Studio commands. Workspace grows
  to 28 members.
- **ECS/physics concurrency-declaration sweep** (~20 commits, #3250/#3252/
  #3253/#3261-#3267/#3275/#3304/#3113, plus #2690/#2424/#2425/#2762/#3312) —
  continuing the M27 declared-access + lock-order documentation effort:
  declared read/write access for physics-sync, texture-flip animation, and
  wander-physics systems; documented lock order for physics and weather
  resources; isolated physics test guards and query bootstrap; released
  repeated transform read guards; hoisted player water-weather sampling and
  deferred player save actions out of guard-held sections; resolved
  diagnostic forms after storage snapshots instead of during; eliminated
  residual lock-order edges (#3312) and documented the concurrency
  guarantees the whole sweep establishes (#2690).
- **Audit-skill inventory refresh** (9 commits, #3035/#3046/#3075/#3080/
  #3087/#3091/#3129/#3143/#3272) — re-derived and re-documented checklists
  and inventories across the scheduler, renderer, NIFAL, SpeedTree, audio,
  streaming, and UI audit skills so their stated coverage matches current
  code (e.g. UI's default+installed-corpus test counts, renderer audit
  geometry, NIFAL boundary inventory).
- **Prior doc-rot batches merged in** — #2262/#2263/#2273 (#2264 found
  already fixed), #3283/#3281/#3276/#3274 (from the 2026-08-24 audit
  sweep), and #3147/#3162/#3163 closed as already-fixed with a status
  comment left on the parent exterior-readiness epic (#2377).
- **EX-10/11 terrain-seam closeout** (#2371, `355e66a1`) — wired the
  live `terrain.seams` checker into `m-exteriors.sh`'s capture-mode gate;
  live cross-plugin validation found FO4's per-cell boundary-normal
  disagreement is a benign authoring convention (now informational, not
  fatal) but also a genuine 3-vertex height crack at Commonwealth cells
  (3,0)/(4,0) — filed as #3306. The other two EX-10/11 items split off by
  this closeout: #3307 (active VWD culling) investigated and found blocked
  deeper than framed — baked `.bto` LOD quads carry no per-object
  identifiers to cull at; #3308 (reversed-Z) partially landed — a
  scale-aware near plane (`Camera::for_content_scale`) gives a ~50×
  depth-resolution improvement at the 250,000 BU LOD ring, while the full
  reversed-Z convention flip stays open as its own multi-session effort.
- **Renderer** (#3298, `ae7179a3`) — `GpuBuffer::create_empty_device_local_buffer`
  makes the global geometry SSBO rebuild resumable across frames instead of
  one atomic upload.
- **This session's 27-issue doc-rot batch** (9 commits, `cad6025d..2bcaf1cc`)
  — closed a curated batch spanning audit-skill doc drift (`IsCollisionOnly`,
  `BSSegmentedTriShape`, `DeferredDestroyQueue`, `profile.rs` scope gaps),
  stale ROADMAP/game-compatibility parse-rate figures (Oblivion 99.93%→100%
  after the #3082 baseline regen; Starfield 99.64%→99.99% after #2105),
  GpuCamera/GpuMaterial doc-sync sites (336→352 B, missing field-table rows,
  a dead test-name citation), NIF/NIFAL comment drift (BSVER ranges,
  EmissiveSource gating, pre-#2059-split file pointers), sfmaterial
  doc-precision gaps, the scripting-pipeline docstring, FO4/CHARAL GMST
  authoring drift, and one real code fix: FNV's `EsmIndex::recipes`/
  `recipe_records` doc comments had COBJ and RCPE backwards (RCPE is FNV's
  live recipe format, 106 records; COBJ is the FO4+ successor, an empty
  GRUP header on FNV) — added a standalone RCPE regression floor alongside
  the fix. 7 of the 27 issues needed no edit, already resolved by
  intervening sessions; closed with an explanatory comment instead.
  Gathering this close's ground truth also found and fixed 3 more advisory
  audit-skill symbol drifts (`AddonIndex`, `PlacementLodProvider`, plus the
  `IsCollisionOnly` italicization), dropping the validator's advisory count
  from 16 to 7 (the remainder are label-name/doc-format false positives).

Net: tests 5972→5996 (+24, 0 failing, 163 ignored); Rust `src/` LOC
434 208→436 665 (+2 457), total 465 464→467 937 (+2 473); source files
956→959 (+3); workspace members 27→28 (+1, `byroredux-sdk`); open issue
directories 3176→3183 (+7). No milestone opened or closed. Bench-of-record
remains `34074b93`, now 557 commits stale (folded into R6a-stale-20 at this
close — no shader files touched this session; the one geometry-path
addition, #3298, is noted but not treated as a new measured-cost source).

---

## Session 73 — "Blade Runner": Canonical material lighting response: BGEM glass optics, soft/rim/back Bethesda lighting, and the Cornell L3-L5 rungs  (2026-08-25, `3d0d7f16..cdd9aa41`, 6 commits)

A short, single-arc follow-on to Session 72's audit closeout, picking the
material-recovery plan's R5 (canonical roles) and R4 (Cornell oracle) rows
back up. The canonical `GpuMaterial` gained the two authored-response families
still missing from the PBR/legacy-lobe split — BGEM glass optics and
Bethesda's soft/rim/back lighting terms — and the Cornell oracle grew the
volumetric and material-population rungs the recovery plan had left as open
scope.

- **BGEM v21+ glass optics** — `glass_fresnel_color`, `glass_refraction_scale`,
  `glass_blur_scale`, and `glass_blur_scale_factor` land on `Material` and
  `GpuMaterial`, wired through `material_translate.rs`, the NIF BGEM import
  path, and `triangle.frag`'s glass roughness/dirt-overlay sampling.
  `GpuMaterial` grows 364→396 B. New `bgsm_merge.rs` coverage pins the
  translation.
- **Soft/rim/back Bethesda lighting response** — `MAT_FLAG_SOFT_LIGHTING`
  (bit 13), `MAT_FLAG_RIM_LIGHTING` (bit 14), and `MAT_FLAG_BACK_LIGHTING`
  (bit 15) join the generated shader-constant catalog, backing new
  `lighting_effect_1/2`, `subsurface_rolloff`, `rimlight_power`,
  `backlight_power`, `fresnel_power`, `grayscale_to_palette_scale`,
  `lighting_mask_map_index`, and `back_lighting_map_index` fields. `lighting.glsl`
  and `pbr.glsl` gain the response calculations, sharing the selected light's
  visibility with the existing PBR lobe. `GpuMaterial` grows 396→432 B (92
  hashed scalar fields, up from 83); `render_debug` gains a material-role
  visualization mode.
- **Cornell oracle L3-L5** — the `--cornell-oracle` manifest grows an
  open/partitioned volumetric non-leakage pair (L3/L4) and a categorical
  dielectric/metal/glass/normal-role material-population rung (L5). CPU tests
  pin CLI selection and one-variable scene construction for all six rungs;
  L0-L4 pass on the RTX 4070 Ti, L5 is written and ready but not yet executed
  in this no-GPU environment.
- **Doc sync + skill-drift fix** — `m47-2-design.md` and
  `nif-engine-translation-layer.md` status sections were refreshed in-session
  (`56a26547`); `rt-lighting-material-recovery.md`, `material-abstraction.md`,
  `nifal.md`, and `shader-pipeline.md` were reconciled to the 432-byte
  contract in the same commit that landed it (`cdd9aa41`). At session close,
  `audit-renderer`'s `GpuMaterial` size documentation
  (`gpu_material_size_is_364_bytes`, stale as of this session's own growth)
  was corrected to `_432_bytes` with the full growth chain, and a matching
  stale byte-budget comment in `scene_buffer/constants.rs` (348 B → 432 B)
  was fixed alongside it.

Net: tests 5965→5972 (+7, 0 failing, 163 ignored); Rust `src/` LOC
433 473→434 208 (+735), total 464 639→465 464 (+825); source files, workspace
members (27) and open issue directories (3176) unchanged. No milestone opened
or closed. Bench-of-record remains `34074b93`, now 510 commits stale (folded
into R6a-stale-20 at this close — see Known Issues).

---

## Session 72 — "Memento": Quest/scene fragment expansion, save-load hardening, audit closure, and CI buildability  (2026-08-24 → 2026-08-25, `eb2e2445..df162912`, 36 commits)

This session converted the prior nif-deep audit's highest-risk findings into
shipped fixes while expanding the runtime surface those fixes protect. The
first track grew compiled Papyrus fragment execution from the initial quest
effects into scene phases, aliases, global/conditional/reference effects and
package/cinematic control. The second made save/load failure visible and
non-destructive. The closeout then restored CI's native Vulkan dependency and
drained two live ECS lock-order cycles.

- **Quest, scene and scripting runtime** — SCEN fragment population and phase
  dispatch landed; quest fragment cascades are queued and bounded; global
  values, `GetStageDone` conditionals, persistent reference `Disable`, actor-
  specific trigger gating, horse tethering and shared package re-evaluation
  gained canonical ECS sinks. Save registration now includes globals,
  continuations and reference-enable state.
- **Save/load reliability and UI** — quicksave/load now publish player-facing
  messages, quickload falls back newest-to-oldest across corrupt slots, typed
  column decoding happens before destructive teardown (#3163), dead actors are
  reconciled even on an unexpected apply failure, and exterior reload uses a
  full-radius bootstrap before FormID delta overlay (#3280).
- **Safety/correctness audit fixes** — the ESM GRUP walker shares a bounded
  recursion budget (#3237); Ball/Capsule/Cylinder collider inputs are bounded
  like Cuboid (#3238); NIF light direction, morph original-index alignment,
  canonical BGSM specular selection, FO4 WATR fog decoding, and mapped morph
  weight synchronization were corrected (#3232/#3233/#3234/#3270/#3244).
- **Signal and regression guards** — CI now compiles past FSR after Vulkan
  headers were installed in every relevant job, exposing separate runner gaps
  (headless wgpu adapter, Python in the shader container, XKB in lavapipe) that
  still keep the overall workflow red. The current ABBA leg additionally
  exposes six acquisition-order failures in binary tests despite #3260/#3303,
  so lock-order signal is improved but not clean. The ECS cached-pointer model
  gained a scoped Miri job, the scheduler's zero-conflict invariant became
  cargo-test reachable, and focused
  guards landed across LVLI, UI capture, AVM1 request IDs, HKX malformed input,
  Material finiteness, NIFAL roles, and storage dirty ordering. #3259 restored
  exhaustive example compilation; #3260 and #3303 broke two lock-order cycles.

Net: tests 5869→5965 (+96, 0 failing); ignored 161→162; Rust `src/` LOC
426 409→433 473 (+7064), total 457 584→464 639 (+7055); source files remain
956 total / 886 outside `tests/`; workspace members remain 27; open issue
directories 3123→3176 (+53). The bench-of-record remains `34074b93`, now 503
commits stale; no GPU is available in this environment for the 75-run refresh.

---

## Session 71 — "The Perfect Storm": Exterior Tranche C/D closeout, WATAL convergence, GPU morph-target blending, and a nif-deep audit sweep that found five HIGH bugs  (2026-08-20 → 2026-08-23, `bb0b92f2..bfdc3d3f`, 95 commits)

The session picked up where Session 70 left off — WATAL "near-complete" — and
spent its first half finishing two parallel tracks: closing every checklist
item across the exterior-readiness plan's Tranche C/D (EX-09/17 persistent-ref
identity + exterior save/load, EX-10/11 terrain-seam validation, EX-14/15
worldspace-persistent-CELL resolution, EX-16 NAVM residency), and driving
WATAL's remaining edge cases to convergence. With both closed out, the session
shifted to GPU work — #3231's four-phase morph-target-blending pipeline
landed end-to-end, and #2221 wired the last unconsumed animated-material
sinks into the draw path — then closed with a full `/audit-suite --preset
nif-deep` sweep that surfaced five HIGH-severity, previously-unflagged
defects.

- **Exterior continuity (EX-09/17, EX-10/11, EX-14/15, EX-16, #2369-#2372)**
  — FormId→Entity persistent-ref identity index landed for both ordinary and
  worldspace-persistent cells (`5784a060`, `27ae9e09`), unblocking exterior
  save/load (`0a847910`) and closing a cross-plugin deleted-ref bug + WRLD-merge
  flag (`0cef6fc0`) — all 8 EX-09/17 items done. Adjacent-cell terrain-seam
  checking landed live (`a03e55d6`, `1746c4f0`) with corpus-derived LAND
  value-plausibility guards (`e67756ca`). A WNAM parent-chain walk fixes
  worldspace-persistent CELL resolution for quest actors living only in a
  parent worldspace (`cf22abc7`). NAVM streaming residency (`dd36d534`) plus a
  from-scratch single-tile A* pathfinder with shared-edge waypoints
  (`81da1e9b`, shared helpers `15183596`) now drives locomotion in
  wander/patrol/escort/follow/travel/guard — the first pathing any NPC
  procedure has had beyond straight-line walk. REGN ambient-sound directives
  now resolve and play live per resident cell/tile off a new SOUN.FNAM decode
  + FormID→archive-path resolver.
- **WATAL convergence** — ~35 commits (`c329a91c`→`a6b70773`) closed buoyancy
  quiescence, ripple-audio cadence isolation, caustic-history reset,
  cross-game clock-cycle gating, growable water params as an SSBO, and a
  from-shipped-bytes re-decode of the FO3/FNV DNAM tail. `fa515b9c` unified
  mesh-water translation into one path.
- **GPU work — #3231 morph-target blending, #2221 animated sinks, #1749
  closeout** — #3231 landed in four phases: NIF-side vertex-delta extraction
  (`c1339301`), `GpuInstance` 128→160 B growth (`5f4dea46`), the
  `skin_vertices.comp` blend dispatch (`eac9b0e0`), and Phase D wiring the
  real per-entity `MorphSlot` GPU resource end-to-end (`d0322785`). #2221
  wired the remaining animated alpha/color/shader/flipbook sinks into
  `DrawCommand`, growing `GpuMaterial` 348→364 B (`7fbc5baf`). #1749's
  long-running `VulkanContext::new()` extraction finally finished, splitting
  `context/mod.rs` into `init.rs`/`teardown.rs` (`6fad32ac`).
- **`/audit-suite --preset nif-deep`, 13 findings, 5 HIGH** — NIF came back
  clean; NIFAL and Safety each found two new HIGH bugs: `spawn_nif_lights`
  rotates a placed light's position but never its direction (#3232); a
  second, non-canonical BGSM→texture-role resolver swaps the smoothness mask
  for the real specular map, and the same day's `900aa081` MSWP work widened
  its reach (#3234); the ESM/ESP GRUP-tree walker has no recursion depth cap
  unlike its NIF-side sibling — a crafted plugin can stack-overflow the
  engine (#3237); and `Ball`/`Capsule`/`Cylinder` collision shapes never got
  the ceiling clamp `Cuboid` got under #2543, so a corrupt-but-finite radius
  reaches Rapier's broadphase unbounded (#3238). A fifth HIGH surfaced hours
  after the sweep closed: `d0322785` landed the exact GPU consumer #3233's
  morph-target index-desync finding was conditioned on, escalating it from
  dormant-MEDIUM to live-HIGH the same day it was filed — escalated on
  GitHub post-discovery. The incremental pass caught a sixth real bug the
  subsystem sweep missed: `900aa081`'s per-shape MSWP loop compares against a
  mutating value instead of the fixed original, breaking documented
  later-wins semantics (#3242, MEDIUM). Five LOW doc-drift/test-gap findings
  (#3236, #3239-#3241, #3243) were fixed and closed same-session; #3232,
  #3233, #3234, #3237, #3238 (all HIGH) and #3242 (MEDIUM) remain open.

Net: tests 5623→5869 (+246, 0 failing); Rust `src/` LOC ~413 277→426 409
(+13 132); total LOC ~441 249→457 584 (+16 335); source files 873→886 outside
`tests/` (937→956 total); workspace members unchanged at 27; open issue dirs
2972→3123 (+151); bench-of-record unchanged at `34074b93`, now 466 commits
stale (was 84) — folded into the standing R6a-stale-20 tracker, no GPU device
available in this environment to re-run it.

---

## Session 70 — "Waterworld": WATAL reaches near-complete per-game coverage, CHARAL's wiring gap closes, and two exterior-streaming ownership audits  (2026-08-18 → 2026-08-20, `82904bed..1a428278`, 284 commits)

This is a large, multi-track close spanning several days and, for long
stretches, more than one concurrent working session — the commit volume alone
(284, versus the usual few dozen) reflects that. By far the dominant thread is
WATAL: what began the session as a partially-wired water pipeline ended it
with legacy per-game translation, current/flow physics, buoyancy/damage, and
gameplay contact events built out across essentially the full game roster.
Running alongside it: CHARAL's own audit-flagged wiring gap (docs/audits/AUDIT_CHARACTER_2026-08-15.md's
"~60% of shipped CHARAL is runtime-dead" finding) closed for the games it
named, PACKAL landed its first two ambient-AI package slices, a long tail of
individually-filed NIF/ESM parser-correctness issues drained, and two
exterior-streaming ownership/coverage audits extended the EX-10/11/14/15 LOD
and precombine work from earlier sessions.

- **WATAL — water subsystem near-complete build-out.** Legacy per-game WATR
  translation across Oblivion, FO3, FNV, Skyrim, FO4, FO76, and Starfield
  (rain damping/velocity/ripple size, specular radius/brightness/sparkle,
  displacement simulators, noise falloff, oceanness scattering, absorption
  ranges); current/flow physics (rapids projected onto XZ, cell-authored
  current velocities, atmospheric wind on floating bodies, flowmap scale);
  full-detail and distant-LOD wave tessellation with shared-wind-driven
  displacement; buoyancy/damage/drowning with audio filtering while
  submerged; splash/ripple gameplay events routed to the strongest
  overlapping surface; caustic transport with top-side-normal correctness;
  underwater fog and bounded sun shafts; and mesh-based water as its own
  dedicated pass (physics volumes, normal maps, optical-flag translation,
  legacy-shader routing across game generations). The vertex/fragment shader
  side changed with it — the vertex water ABI itself, a third authored
  material layer's velocity/normal blending, degenerate mesh tangent/foam-flow
  frame stabilization — landing #2371's precombine/VWD-audit work (below) in
  the same window as this shader churn without touching it.
- **CHARAL wiring sweep.** Closed the Session 67 audit's "~60% of shipped
  CHARAL is runtime-dead" finding for the games it named: FO3's leveling
  model no longer shadowed by FNV's (`#2941`), NPC_ Use Stats/Use Traits
  template inheritance resolved (`#2956`), every ruleset builder validated
  against a real master's AVIF (`#3095`), FO3/FNV resistance formulas floored
  at zero and Action Points' player-only scope flagged unsourced (`#2939`,
  `#2937`), perk ranks range-checked and ghost `set_rank(0)` entries rejected
  (`#2944`), combat.rs/stealth.rs brought into the audit's declared scope and
  wired to CHARAL's Melee Damage row (`#2962`, `#3092`), HitEvent::blocked
  wired to the aggressor's held Block action (`#2976`), and unsaved XP
  accumulation now aborts the save loudly rather than silently (`#2947`).
- **PACKAL — Skyrim+ ambient AI execution gap.** Proposed
  (`d8b37b25`, scoped against a real Skyrim+ ambient-shape survey,
  `ac7cfe8f`) then landed its first two slices: ambient Sandbox
  (`14a80fe8`) and ambient Patrol (`8a71d87a`).
- **Exterior streaming — two ownership/coverage audits (EX-10/11/14/15).**
  `#2371`: live LOD residency coverage (overlap / full-detail overlap /
  churn, `235c787c`) and a live audit of the EXAL §5.2 VWD-culling
  invariant reusing that same overlap logic (`2a84ab97`) — both read clean
  on real Skyrim data and are wired into `m-exteriors.sh`'s hard gate.
  `#2369`: precombine geometry got its own `world.owners` reclaim class
  (`78f190a3`), distinguishing a precombine-specific leak from the generic
  `cell_root_rows` aggregate.
- **NIF/ESM parser correctness — a long individually-filed tail.** FO3
  BSShaderProperty.shader_type capture (`#2320`), the fo3nv_f1 bit-22
  Tree_Billboard/Own_Emit mixup (`#2319`), NiBlendFloatInterpolator followed
  in emitter-rate extraction (`#2548`), bhkRigidBody's non-collidable Havok
  layer honored (`#2549`), the controller `until=10.1.0.103` Data ref read
  across 9 controller types (`#2562`/`#2563`), FO4 FaceTint's cubemap/
  wrinkle-map slots (`#2999`), the full BGSM/BGEM texture-role set forwarded
  through material fill (`#2594`, `#2601`, `#2627`, `#2626`, `#2622`),
  `NifImportRegistry` key normalization unified across loaders (`#3038`),
  QUST given a multi-type dialogue/scene walker (`#2908`), REFR XLOC parsed
  and activation gated on lock state (`#3098`), authored weapon reach/speed
  given a canonical landing site (`#3096`), and terrain/water tangent
  orthogonalization corrected for degenerate Z-up frames.
- **Save/plugin/renderer hardening.** Persistence made "truthful and
  player-facing" (`8a56a2b6`), ESM schema/localization fidelity preserved
  (`a05b2c2e`), CELL identity/overrides preserved across masters (`3ac08105`),
  FO4 item schemas decoded (`0a220b68`), and a temporal/GPU-resource-contract
  hardening pass across TAA/SVGF and the acceleration structures
  (`506fcfe4`).

Net: tests 5303 → **5602 passing** (+299), 0 failing, 159 ignored (was 143).
Rust source lines ~396 037 → **~413 277** (+17 240); total ~422 794 →
**~441 249** (+18 455). Open issue directories 2963 → 2972. The FSR
bench-of-record (`34074b93`) is now 369 commits stale — the R6a-stale-20
tracker's fifth fold, driven almost entirely by the WATAL shader rewrite
above; see [Known Issues](ROADMAP.md#known-issues) for the harness-still-valid
re-run recommendation. Two advisory audit-skill symbol references
(`enhancement`, `prod_loc`) were italicized rather than backticked, per the
skill-drift gate's own resolution rule — no path drift found.

---

## Session 69 — "Backdraft": a transported combustion solver, and the nine boundary fixes that cleared the way  (2026-08-17 → 2026-08-18, `e3986e38..348f4cd0`, 34 commits)

Session 68 gave `GpuFogVolume` three fog profiles and gave explosions a
per-entity clock, but left fire *lighting* in its own opt-in module behind
`BYRO_FIRE_LIGHTS`, deriving a reach that the workspace's one red test had
been flagging as oversized for five sessions running. This session opened by
draining the nine subsystem findings the 08-16 sweep had filed against
non-renderer code, then spent its remaining twenty-five commits turning the
fog slice into an actual transported combustion solver — advection around
solid geometry, reaction chemistry, soot formation and oxidation,
self-shadowing, overpressure — with every rate and threshold hoisted into one
canonical module rather than tuned per effect. The `fire_lights` module did
not survive that arc, and neither did the red test: surface illumination from
fire is now reduced out of the transported field itself, inside the renderer,
and it is on by default.

- **Boundary fixes, nine subsystems (`b8c4e6af` → `b434e4c0`).** PHYSAL
  hardened its collider conversion — parry panics rather than returning `None`
  below its documented three-point convex-hull precondition, so the boundary
  now rejects the knowable bad input before entering the library (#3066, plus
  #3064 / #3065 / #2868 on ragdoll sizing). The marker-bearing-NIF gate was
  wrong in kind, not just in game-era coverage: BSXFlags bit 5 means *marker
  children are present*, never that the whole file is a marker, so the
  whole-file skip is gone and the shared walker culls children individually
  (#3036, #3102). Body-mesh selection learned that `characters\_male` is a
  historical directory name rather than a gender discriminator, and that FO3 /
  FNV child races select `child*upperbody` via RACE DATA flag `0x04` (#3037,
  archive listings re-verified against Oblivion, FO3 and FNV). The player now
  seeds from base NPC_ `0x00000007` rather than the placed reference (#3099).
  Terrain LOD moved onto legacy texture quads through the EXAL boundary
  (#2371, #2452, #3100).
- **Per-game texture slots stop at the NIF import boundary (`86c41022`).**
  Skyrim emission gated on `SLSF2_Glow_Map`; FO4 palette/specular and FO76
  specular routed into canonical material roles; `BSShaderType155` normalised
  at import. The same game-aware context now covers REFR texture overrides,
  and unresolved authored slots are counted per game and per slot instead of
  vanishing (#2579, #2694, #2713, #2997, #2998, #3068, #3085) — a NIFAL
  boundary tightening, not a shader change.
- **Embedded FormIDs remap by load order (`7fd85326`).** VMAD, REFR and XPRI
  references are promoted into global load-order space, and regular/light slot
  exhaustion is now rejected up front rather than being allowed to manufacture
  FormID aliases (#2698, #2906).
- **CHARAL selects one policy at the parser boundary (`b434e4c0`).** Authored
  AVIF identities are normalised and damageable NPC health derives from the
  chosen policy; stored-stat behaviour is preserved for the later Creation
  games. Saves carrying the old Skyrim enum-space Health key are invalidated
  rather than silently reinterpreted (#1663).
- **Combustion and lighting coupled (`0ce1e6e6`, `2325c1de`).** First the two
  light producers were made to share one encoder — `gpu_light_from_emitter` in
  `render/lights.rs`, taking physical metres, scene-linear radiant intensity, a
  resolved attenuation model and an explicit visibility policy — so a
  procedural emitter could not grow a second, subtly different light contract
  beside authored `LIGH` records. Then `fire_lights.rs` was deleted outright:
  surface illumination is no longer derived from the analytic primitive but
  *reduced out of the transported field*, in
  `Volumetrics::append_combustion_surface_lights`, keeping the same
  authored-LIGH suppression so derived lights stay additive only where vanilla
  placed nothing. `FogSource` demotes to diagnostic provenance and the
  canonical profile is selected once at the authoring-to-ECS boundary
  (`d560427c`), giving the solver a game-independent input contract.
- **The transported solver (`2325c1de` → `034ccaa3`).** Combustion advects
  around solid geometry (`715b9230`), separates the flame inlet from the
  reaction zone (`74f949d4`), unifies the fire/explosion regimes under a
  bounded reaction heat (`b3ee5192`), self-shadows (`9e1ed0b5`), carries
  spectral scattering (`e56d7654`) and preserves optical properties through
  transport (`771e322d`). Explosion overpressure is transported as its own
  decaying field (`2155cc91`) and vorticity is restored downstream
  (`034ccaa3`). Dense slabs integrate analytically so smoke converges instead
  of brightening without bound, with thermal source provenance tracked in an
  R32F history sidecar so fire and explosion trails share one short history
  (`c98436b7`, fixes #2241 and #2809).
- **Soot chemistry and canonical constants (`9fb51301` → `1393896c`).**
  Fuel-rich soot formation, oxidation in hot lean regions, and dilution of the
  expanding volume, with the yields, rates and temperatures hoisted into
  `crates/core/src/combustion.rs` and mirrored into GLSL through the generated
  shader-constant path (`20839b28`, `1393896c`) rather than duplicated per
  call site. Explosion impulse is decoupled from the authored effect lifetime
  (`f20385ee`) — lifetime governs cooling-smoke persistence, radial expansion
  is an impulse.
- **Explosion afterlife (`4a35819e` → `348f4cd0`).** Expired explosions linger
  as smoke inside one canonical window rather than popping out, with a seeded
  transported shell, retained cooled-aerosol lift, and a test pinning the
  linger window so the tuning cannot drift silently.

Net: tests 5263 → 5303 (+40) and, for the first time in five sessions, **zero
failing** — the `fire_lights` derived-reach canary was deleted along with the
module it guarded, not fixed. Rust `src/` LOC +3 652; total +3 891; source
files 932 → 933. Workspace members unchanged at 27; open issue dirs unchanged
at 2963; 22 distinct issues referenced. No milestone opened or closed.
`volumetrics_inject.comp` grew 1009 → 2625 lines (SPIR-V 64 776 → 156 004 B),
which pushes bench-of-record `34074b93` to 84 commits stale and makes
R6a-stale-20 the most urgent it has been — a compute shader that grew 2.4×
against an unmeasured baseline.

## Session 68 — "The Truman Show": a thirteen-report sweep, a native UI for the playable slice, and gates that stop lying  (2026-08-15 → 2026-08-17, `83655bdf..23068af0`, 26 commits)

Session 67 closed on the observation that the four owner-audits added at the end
of Session 66 were finding what the shape-checking audits structurally could
not. Session 68 took that to its conclusion: **thirteen reports in a single
08-16 sweep**, the largest to date, filing #3008 through #3098. Unlike Session
67 this is a deliberate refill — only the UI and renderer slices were worked
down in-session, so the backlog is the sweep's output rather than its residue.
The other arc is the playable vertical slice growing the two things it lacked:
a UI the player can actually operate, and smoke gates that fail when the thing
they gate is broken.

- **The gates were lying, and now they don't (`23068af0`).** `/audit-runtime`
  found all three playable gates unsound at once, which is the single most
  useful finding of the sweep because every other gate-verified claim rested on
  them. `p0-door-interaction.sh` and `p1-character-traversal.sh` were
  deterministically RED from one reworded log line; `p2-melee-core.sh` *passed*
  on a fixture whose player had no floor, because it asserted `physics_synced`
  and never `grounded`; the walkable-spawn gate certified the camera column
  while the character spawns at the door column; and no CI job ran any of them,
  so all three exited 0 whenever Skyrim data was absent. Fixed with a
  `playable-smoke.yml` workflow, a `check-playable-smoke-contracts.sh` contract
  checker that pins each gate's own assertions, and a 535-line `scene.rs`
  rework. Addresses #3000–#3003 and #3007 — none auto-closed, since the commit
  body carried no `Fix` refs.
- **Native UI: inventory, settings, and input the engine can drive
  (`09682c71`, `4a404f5c`, `ef3b5fd0`).** An egui inventory screen reading the
  canonical `Inventory`/`EquipmentSlots` components, with equip/unequip on
  armor carrying authored biped slots; FO4/76 now keep Mods, Junk and Misc
  distinct (a component-bearing MISC record is Junk, an OMOD's loose MISC
  object is a Mod). Settings persist to the platform config directory and apply
  live, with occupied-key binds swapping the two actions rather than silently
  unbinding one. `InjectedKeyHold` plus `InputHoldCommand`/`InputLookCommand`
  give the debug server bounded synthetic input — which is what made
  `p1-character-traversal.sh` possible at all.
- **P2 combat core (`eb5d76fe`, `adbc3f77`).** Skyrim race Health + signed ACBS
  offset → actor-owned bone ray hit → bound Attack edge → canonical `HitEvent`
  → layered damage → one `Dead`/AI-disable transition → the existing 18-body
  ragdoll, all through the production path rather than a test harness.
  `EquippedWeapon` selects the highest authored damage with a FormID tie-break.
  A core checkpoint, not P2 closure: the fixture player is unarmed and so
  exercises the explicit 8-damage fallback, and authored attack/hit/death
  animation, corpse looting and save→reload continuity all remain open.
- **R3 measurement closed (`e6d96c4f`, `8e7582ed`, `3d3e3a7b`).**
  `scripts/rt-lod-sweep.sh` swept `{1e-6,6,16,32,64}` across Cornell,
  Prospector, Whiterun, MedTek and Dugout with separate counter and timing
  passes; scale 6 is the largest candidate above the 0.995 linear block-SSIM
  floor (worst 0.996442). A three-repeat L2 gate and a one-million-unit
  translated variant exposed a 256-ULP absolute-space origin jump — 16 whole
  world units — so the shared helper now steps in camera-relative space before
  reconstructing an absolute ray origin, restoring blocker hit/visibility
  agreement. `RenderDebugMode` makes the decomposition views live-selectable
  through `render.debug <mode>` without spending another instance-flag bit, and
  `GpuSelectedRayProbe` returns one bounded pixel record (the selected uploaded
  `GpuLight`, ray origin/direction/tMin/tMax, visibility mask, averaged
  transmission, committed hit). `GpuCamera` grew 336 → 352 B with an appended
  `render_debug` uvec4, which all six `CameraUBO` re-declarers carry through.
- **Volumetric fog gains combustion (`5be840d2`, `0ff7b537`, `8170c007`).**
  Homogeneous, smoke and flame profiles on `GpuFogVolume`; a `CombustionState`
  component giving explosions the per-entity clock that persistent fire and
  smoke don't need; depth-aware bilateral reconstruction and a retuned froxel
  grid; particle spawn-size variation and stable roll preserved. The save
  subsystem's completeness guard caught `CombustionState` shipping unclassified
  and was the workspace's second red test until this close, where it was
  classified `NOT_SAVED_BY_DESIGN` — its `start_time_seconds` is an *absolute*
  engine-time stamp, so restoring one would either read as already-expired or
  replay a fireball against an unrelated clock.
- **Bug-bash: UI and renderer.** `b661d20e` closed the UI audit's D1–D7
  findings — fatal ABC injection on four shipped FO4 menus now degrades to "no
  host object" instead of failing outright, the host bridge's movie-keyed
  `BTreeSet`s and `NavigatorState.loads` are bounded, and the AVM1 request-ID
  heuristic no longer strips leading integral Numbers from non-`GameDelegate`
  calls. `999478ef` (#2914, #2915, #2921) deleted the dead single-shot BLAS
  path — `build_blas_for_mesh` had zero callers workspace-wide — and defused a
  latent `draw_frame` panic in the TLAS scratch-shrink arm, which now allocates
  at peak + alignment padding and swaps rather than destroying first.
  `9aea0aa0` (#2928, #2919, #2918, #2922, #2781) sized the BLAS budget off the
  smallest heap.
- **Smaller landings.** FO4 WATR visual-data decoding (`47e7eb66`), texture
  upload batching (`687e0a67`), `FxHashMap`/`FxHashSet` across hot collections
  (`5d47f073`), NPC FaceGen handling (`869cdf76`).

Net: tests 5179 → 5263 (+84), still one failing (unchanged: the `fire_lights`
canary, now five sessions running). Rust `src/` LOC +13 349; total +8 067;
source files +14; workspace members unchanged at 27. Open issue dirs 2823 →
2963 (+140); 34 distinct issues referenced. No milestone opened or closed.
Bench-of-record untouched at `34074b93` and now 49 commits stale — filed as
R6a-stale-20, three days after stale-19 was cleared.

## Session 67 — "Groundhog Day": eight audit reports, two of them a subsystem's first ever; the bench becomes reproducible  (2026-08-13 → 2026-08-15, `654e3be6..819c4491`, 65 commits)

Session 66 drained a twelve-report backlog; Session 67 refilled it deliberately
and then drained most of that too. Eight reports landed — ESM, ECS, physics and
incremental on 08-13, the `rt-deep` suite (renderer + performance + concurrency)
on 08-14, CHARAL on 08-15 — and 33 of the 45 non-merge commits are `/fix-issue`
bundles, 136 distinct issues referenced. Two of the eight were the **first audit
their subsystem has ever had**, which is the point of the four owner-audits added
at the end of Session 66: `/audit-esm` and `/audit-character` exist precisely
because `/audit-ecs` checked those components' *shape* while nothing checked
their *numbers*. No milestone opened or closed; this was backlog drainage plus
the bench work that makes the next one measurable.

- **CHARAL's first audit — the numbers held, the wiring did not.** 34 findings
  (1 HIGH, 14 MEDIUM, 19 LOW) across six dimensions. **62 constants verified
  against the capture documents with zero numeric mismatch** in any derived-stat
  formula; the cross term is non-zero in exactly the one row that should have it,
  rounding modes appear only where documented, and the "cap `0` means uncapped"
  trap turned out to be designed out (`f32::INFINITY` sentinel, no `Default`
  derive). What the coverage matrix found instead: **~60 % of shipped CHARAL is
  runtime-dead** — five of seven games have complete, tested rulesets and only
  FO4 and FNV reach an actor, while `regen` is registered and permanently no-ops
  and `affliction_tick_system` is never registered at all.
- **The HIGH: a level that was never a level (`#2955`).** `NpcRecord::level` is
  overloaded on FO3/FNV — with the ACBS `PC Level Mult` bit set it carries a
  fixed-point multiplier on the *player's* level. It was being written verbatim
  into `CharacterLevel` and seeded as `actor_level`, so 268 FNV / ~190 FO3 base
  actors read as level 500–4000, made every leveled-list entry eligible, and
  always drew the top tier. `calcMin` is now parsed on all four ACBS layouts and
  a single `effective_actor_level` helper gates every consumer; a probe over
  vanilla `FalloutNV.esm` / `Fallout3.esm` confirmed the flag partitions exactly
  the affected records and that `calcMin` decodes to plausible levels (1–21 FNV,
  1–12 FO3). The SIBLING sweep found four further raw-`level` sites in
  `npc_spawn/resumable.rs` the finding had not named.
- **Contract fields with one honouring consumer and one ignoring it
  (`#2932`, `#2933`).** `DerivedStatFormula` carries `scope` and `kind` as caller
  contracts the ruleset deliberately does not enforce. `pool_regen_tick_system`
  ignored `scope`, deriving every NPC's Magicka regen from Oblivion's
  `.player_only()` curve; `GetActorValue` ignored `kind`, leaking FO4 Melee
  Damage's `×(1 + 0.1·STR)` ratio where an actor-value reading was expected.
  Both now gated, with the regen path falling back to the actor's own base layer.
- **RT slice (`rt-deep`).** Glass refraction was multiplying the hit texture in
  twice — it read `GpuInstance.avgAlbedo`, which stopped meaning "material tint"
  at `#1628` — so everything seen *through* glass rendered 2–5× too dark, and the
  `--cornell` harness structurally could not catch it (untextured handles
  collapse the double-multiply to identity) (`#2916`). Composite's `is_sky` arm
  got the indirect half of `#2466`'s fix (`#2920`); the AS↔SSBO index contract —
  a CRITICAL-severity invariant held only by a duplicated predicate 800 lines
  apart — is now pinned by an assert (`#2913`); the skinned-BLAS LRU stopped
  measuring idleness against a counter that swapchain recreate zeroes (`#2925`);
  the TLAS shrink routes through `ensure_tlas_state`'s allocate-then-swap instead
  of publishing a dangling descriptor (`#2929`); and the frame's only
  AS_WRITE→AS_READ barrier now runs on both arms of the `build_tlas` result
  (`#2931`).
- **Sync-validation became a practical gate, and refuted a finding.** Two of the
  concurrency findings were filed as explicit HYPOTHESIS rows under the standing
  no-speculative-Vulkan-fixes rule. A release build with Khronos
  Synchronization Validation over `--cornell` and MedTek Research 01 (32 920
  entities, 300 frames each) reported **zero hazards** — which *refuted* `#2930`
  on the workload that would have exposed it, and left `#2931` to be confirmed by
  tracing the consumer gate instead, since its failure arm is never taken in a
  healthy run. MedTek runs at ~48 FPS with validation live, so this is a routine
  gate rather than the "debug is too slow" framing suggested.
- **The bench is reproducible again (`#2835`).** Bench-of-record was re-taken at
  `34074b93` after `76373774` fixed the orbit/dolly radius (which had been
  measuring distance from the *world origin*, so Prospector and Dugout were
  benchmarking an empty view) and `#2834` corrected FSR's
  `viewSpaceToMetersFactor`. First matrix in which all five scenes actually
  render; R6a-stale-19 cleared after four consecutive folds and 186 commits.
- **ESM / physics / UI.** Packed Creation-Engine `NVNM` navmesh bodies decode
  (`#2738`); the PHYSAL report's 35 issues drove the local/world contract,
  registration order and two scale/height ladders (`#2866`–`#2869`), the wake,
  grounding and cast-exclusion paths (`#2856`–`#2859`), and placement scale baked
  into colliders (`#2834`); the FO4 `BGSCodeObj` catalog and the navigator pump
  were repaired (`#2718`–`#2721`).
- **Documentation and doctrine gaps recorded rather than papered over.** The
  reputation table's keys were named `faction_form_id` while holding `REPU` ids —
  two FormID spaces behind one name in one crate — now renamed and captured with
  their FormIDs in the ruleset document (`#2951`, `#2952`). Where a rule sits in
  the wrong layer (`skill_calc` belonging on `CharacterRuleset`) or a value has no
  citable source (`sentiment()`'s 16-cell bucketing), the gap is now stated at
  both ends and cross-linked to the work that would close it, instead of being
  silently absent (`#2934`, `#2949`).

Net: tests **4942 → 5179 passing** (+237, 1 failing unchanged — the `fire_lights`
canary), Rust `src/` lines ~370 223 → ~379 036 (+8 813), issue directories
2731 → 2823 (+92). Bench-of-record re-taken at `34074b93` (2026-08-14) and 22
commits from HEAD at close — inside the 30-commit window, but the next session
should expect to re-run it.

## Session 66 — "Predator": twelve-report audit sweep and the bug-bash that drained it; exterior slices land  (2026-08-11 → 2026-08-13, `17d9135e..53a398f1`, 69 commits)

Session 65 closed on a playable vertical slice and a physical lighting
backbone; Session 66 spent its budget paying for them. Twelve audit reports
landed on 2026-08-12 — renderer (×2), safety (×2), concurrency (×2), FO4,
Starfield, NIFAL, scripting, performance, tech-debt — and the rest of the
session drained the backlog they produced: 36 of the 51 non-merge commits are
`/fix-issue` bundles, 83 distinct issues referenced. Running alongside that,
the exterior track converted six EX-numbered plan items into shipped slices.
No milestone opened or closed; this was backlog drainage.

- **Audit bug-bash (the bulk).** Renderer: draw-sort key hoisting measured
  then *disproved*, partition self-swap, `GpuBuffer` flush SAFETY comments and
  six undocumented `unsafe` fns (`#2681`–`#2684`); TAA sky-silhouette edge
  crawl plus stale mesh-ID / `Vertex`-size comments (`#2757`–`#2761`);
  `cluster_cull` near-plane precision, glass mesh-ID write mask, `ray_hit.glsl`
  frame mismatch (`#2744`–`#2747`); resize fence null-out, FSR mask writes,
  `GpuInstance` lockstep test (`#2739`–`#2750`); fence-gated bindless
  descriptor writes (`#2715`–`#2717`); every unpinned UBO block size pinned
  (`#2464`); ReSTIR shadow *term* faded rather than the light itself (`#2554`).
- **Materials / NIFAL.** `MAT_FLAG_TRANSLUCENCY` made scalar-reachable, and FO4
  three-channel `_msn` model-space normals stopped having their authored blue
  channel overwritten — the BC1-vs-BC3 distinction now resolves once at load
  time behind a material flag instead of per-fragment (`#2823`–`#2826`). The
  BGSM Phase-1 flag tests were rewritten against the real merge after being
  found to be mirror tests that re-implemented the gate locally and *could not
  fail*, and `merge_external_material`'s `bool` became `MergeOutcome` so
  "resolved and populated" is distinguishable from "resolved and forwarded
  nothing" — the state most Starfield content is in (`#2702`–`#2709`).
  Starfield CDB bytes cached across provider rebuilds and fabricated PBR
  overrides on empty stubs stopped (`#2705`–`#2708`); FaceTint authored slots
  and the MultiLayerParallax inner layer routed (`#2693`, `#2694`).
- **Exterior / EXAL.** Character mode gated on a verified ground probe (EX-04,
  `#2375`); the exterior matrix gated on environment values (EX-05, `#2368`);
  cancellation and resource-ownership soak (EX-08, `#2374`); ground-cover
  canonical types and translate boundary (EX-14 Phase 0); FO4 precombines
  routed by their own CSG name hash (EX-15, `#2369`); Gamebryo NAVM geometry
  and cross-cell connectivity (EX-16b, `#2738`). Baked-LOD 4/8/16/32 bands with
  `.btr` normal maps, far-plane reach and depth policy, and LOD work bounded by
  wall clock with per-phase percentiles (`#2371`, `#2376`). REGN RDAT region
  data and non-climate PNAM parent-worldspace inheritance (`#2737`, `#2735`).
- **Scripting.** VMAD scripts attached on the actor spawn path (`#2662`);
  fragment `Activate()` effects delivered at the head of the next frame
  (`#2654`); an unambiguous quest receiver required for `Reset()` /
  `SetActive()` (`#2653`); Papyrus flag-loop newline crossing and boolean-pass
  fall-through (`#2655`, `#2656`–`#2659`).
- **Concurrency + safety.** Late-stage access declarations completed, the
  scheduler pin floored, spent one-shot markers consumed; TLAS state committed
  only after success; lock-cycle detection generalised to cycles of any length.
- **Refactors.** Four >2000-LOC files split by topic and the two flagged hot
  functions extracted; named-field parsing routed through `CommonNamedFields`;
  `parse_qust` decomposed; image barriers deduped.
- **Left open, deliberately.** `#2809` (froxel temporal clamp gathered from the
  history volume; asymmetric emissive time constant) was investigated and *not*
  fixed: its suggested cheap fix reads a reprojected history emission share
  that is never stored — the froxel is `RGBA16F` carrying `rgb = inscatter`,
  `a = extinction` — and the alternative is a second-pass restructure. Both are
  GPU-verification-only changes on a path where `#2241` is still open, so the
  two confirmed mechanisms were recorded in `volumetrics_inject.comp` instead,
  along with a warning against the radiance-delta "fix" the surrounding comment
  already rules out.

Net: tests 4660 → **4942** (+282), still one failing — the `fire_lights`
derived-reach canary, now unaddressed for three sessions. Rust total LOC
+15 599; source files 868 → 908; workspace members unchanged at 27; open issue
dirs 2533 → 2731. Bench-of-record `28155b79` folded a **fourth** time to 186
commits stale. Found at close: CI has been red on `main` for at least five
commits because the runner cannot find `vulkan/vulkan.h` when building
`byroredux-fsr3-sys` — an environmental break, not a code one, but it means CI
gave no signal for any of this session's merges.

## Session 65 — "Tron: Legacy": playable vertical slice opens; physical lighting backbone; RT decomposition harness  (2026-08-09 → 2026-08-11, `a705423a..65217327`, 36 commits)

With Session 64's audit backlog drained, the project turned from "parses and
renders Bethesda content" to "can be played." Session 65 opened the playable
vertical slice as the governing execution plan, closed its P0 gate on real
Skyrim data, and froze the P2 combat fixture. Running underneath that, two
structural threads: a physical lighting backbone that puts runtime lighting in
meters and radiometric units behind a single legacy translation boundary, and a
ray-tracing decomposition harness built to answer where RT frame time actually
goes before any further optimisation is attempted.

- **Playable vertical slice (new track).** [`playable-vertical-slice.md`](docs/engine/playable-vertical-slice.md)
  sequences P0 input → P1 traversal → P2 combat → P3 UI → P4 objective →
  P5 persistence. **P0 closed** (`fe3431e4`): the Bannered Mare XTEL exit runs
  native prompt → bound E-key edge → `ActivateEvent` → deferred
  `WhiterunWorld (6,-2)` arrival, fixing persistent-worldspace destination
  lookup including negative-grid flooring; pinned by
  [`p0-door-interaction.sh`](docs/smoke-tests/p0-door-interaction.sh). Input
  consumers moved onto a once-per-frame `ActionState` snapshot (`e89b14f0`).
  **P2 fixture frozen** ([`p2-combat-fixture.md`](docs/engine/p2-combat-fixture.md),
  `a51179c6`): `BleakFallsBarrow01` ref `000380B4`, one level-1 Draugr, one
  two-handed weapon family, with a `probe_combat_fixture` example reporting
  inventory and weapon selection. Seat reservations now key on furniture *and*
  actor state and survive cell loads (`#2147`, `#2392`); NPC save/load and
  alias injection reworked alongside (`c4c30afd`).
- **Physical lighting backbone.** New `byroredux_core::lighting` + `radiometry`
  modules establish `Meters` / `ExtinctionPerMeter` and a single
  `BETHESDA_UNITS_PER_METER` conversion, with legacy LIGH/NIF fields entering
  only through `LightSource::from_legacy_world_units`
  ([`physical-lighting-backbone.md`](docs/engine/physical-lighting-backbone.md)).
  On top of it: LGTM inheritance flags and an explicit ambient-fill light type
  (`322f33a8`, `56531828`), fire-temperature classification driving derived
  emissive lights (`b8412ccc`), volumetric emission with temporal history
  adjustment (`edbed7a3`), and colour-space/shader-constant consolidation
  (`a0f75fc5`).
- **Renderer correctness.** Fresnel unified on a self-contained Schlick helper
  across the main and shadow-transport paths (`54af3703`, `f1fa9c38`); the
  unshadowed punctual ambient fill removed (`11a3cafe`); caustic accumulation
  widened to RGB radiance in a three-layer array (`610cb170`); visibility
  layers and an adaptive ray budget split out (`5798e467`).
- **RT decomposition harness.** Ray-query ablation controls with per-variant
  shader builds and interleaved runs (`8131699c`, `e411254f`, `237e64de`),
  bench modes + deterministic camera paths (`f19f7f15`, `c615f8de`), and three
  new scripts — `rt-decomposition-matrix.sh`, `bench-variability-envelope.sh`,
  `check-bench-determinism.sh` — that measure the noise floor before
  attributing any delta to a change. No numbers published yet.
- **Parser + content fixes.** SSE dynamic skin payloads preserved (`#2576`) and
  single-partition skin palettes remapped (`#2577`); baked LOD quads aligned to
  worldspace origins (`#2586`); FO4 precombine handling gained bounding-sphere
  validation and absorption tracking (`fd3f7080`); standalone specular maps
  supported (`79202bfc`); XCLL directional rotation fields named (`65217327`).
- **Water.** `water.dump` / `water.contacts` diagnostics (`9270a202`) and an
  explicit no-water sentinel so an absent CELL XCLW inherits WRLD water while
  authored `INT_MIN`/`FLT_MAX` keeps the cell dry (`6f93b565`).
- **Tooling + audits.** Headless `--list-cells [FILTER]` enumerates every
  interior cell and worldspace in a plugin set, filterable on editor ID and
  display name (`65cc29d6`). ECS and safety audit reports filed for 2026-08-10.

Net: tests 4532 → 4660 (+128) but the suite ends the session **red** — the
`fire_lights` oversized-reach canary now fails at 386.66 units, which is the
outcome it was written to detect. Rust total LOC +10 132; workspace members
unchanged at 27. Bench-of-record `28155b79` untouched and now 116 commits stale
against a session that changed renderer hot paths.

---

## Session 64 — "World War Z": 13-dimension audit sweep + ~95-issue bug-bash across renderer/NIF/physics/save, three feature completions  (2026-08-07 → 2026-08-09, `626614a1..2e5912f5`, 41 commits)

Session 64 opened by finishing three in-flight feature threads — Skyrim's
day/night cycle, the quest lifecycle + alias runtime, and PHYSAL's
packed-Havok collision compatibility — then ran a full 13-dimension
`/audit-suite` sweep (2026-08-07: renderer, NIF, NIFAL, ECS, save,
scripting, safety, concurrency, performance, audio, SpeedTree, tech-debt,
per-game compat) that staged roughly a hundred findings as GitHub issues.
The remainder of the session (2026-08-07 → 08-09) worked through ~95 of
them via two dozen back-to-back four-issue `/fix-issue` batches — the
largest single-session issue-closing sweep to date.

- **Feature completions (pre-audit).** Skyrim's day/night cycle closed out
  (`7a851ab9`); the quest lifecycle + alias runtime reached completion,
  including `quest.show`/`quest.aliases` runtime observability
  (`a844c26b`/`0775df28`); PHYSAL's packed-Havok compatibility layer
  landed — `CollisionAuthoringSummary` census + a conservative
  `PackedAabbProxy` fallback for Clutter/Actor content authored via
  `BhkNPCollisionObject`/`BhkSystemBinary` (Starfield/FO4/FO76's entire
  collision format), closing the "no collider at all" gap later confirmed
  by #2355.
- **Renderer bug-bash (~11 four-issue batches).** G-buffer color formats
  now format-feature-queried like depth (#2502); `record_post_passes`
  made structurally infallible, deleting a dead recovery branch that
  contradicted the #2146 invariant (#2503); a failed indirect-draw upload
  now forces the direct-draw fallback instead of risking a stale-buffer
  GPU read (#2504); water/UI `expect()` panics inside the open render
  pass replaced with graceful skips (#2505); the caustic EMA decay pass
  gained the same stochastic rounding the deposit path already had
  (#2506); water's textured-normal UV precision fixed against large-world
  `freqScale` amplification (#2496); a BLAS-overwrite leak and an
  FSR-failure TAA-promotion gap closed (#2478–#2481); Starfield shader
  struct alignment and CDB safety hardened (#2613–#2616); plus a long
  tail of doc-drift fixes (FSR-mask, material-hash, TBN sign, Disney BSDF
  lobe plumbing) across #2469–#2472, #2474–#2477, #2491–#2501,
  #2507–#2514, #2617–#2620.
- **NIF/NIFAL correctness + doc sweep (7 batches).** KF Euler sign and
  XTEL rotation-mode bypass fixed with a coordinate cross-check
  (#2434–#2437); a clip-handle leak, NIF bulk-read idiom, and skinned
  Havok proxy hardened (#2524–#2531); legacy-particle version gating and
  hierarchical billboard propagation corrected (#2526–#2529); BA2 header
  doc drift closed with new test coverage, plus BSGeometry LOD-slot and
  tangent-normalization fixes (#2629–#2632); Starfield's NIFAL particle
  and collision slices formally documented as N/A / already-closed
  respectively, with a corpus-baseline test guarding the particle claim
  (#2354, #2355); BSGeometry's silent external-`.mesh`-resolve failure
  (the exact #1292 failure shape) now logs on all three exit paths
  (#2357); and a `skyrim_se` `bench_draws_batches` regression report
  (#2351) was investigated and confirmed non-reproducing against a
  60-hour-old baseline regen and the 2026-08-07 runtime audit, not fixed.
- **Physics/collision hardening.** `synthesize_packed_havok_proxy`'s
  unclamped REFR scale could reach Rapier as an effectively-infinite
  cuboid on a large-but-finite or overflowed scale; clamped to the
  existing RT-precision ceiling with a real runtime check backing the
  prior debug-only assert (#2543).
- **Save/scripting/audio.** Save-side `EntityId`/type-coverage guards and
  a `Quest.Start()` mis-lowering fixed (#2535–#2538); a skin-dispatch
  rollback-on-`Err` bug and a size-aware `allocate_vec` closed (#2522,
  #2523); a shared reverb-send gate helper extracted in audio dispatch
  (#2405).
- **Tech debt.** TD8 dead-code sweep removed four unused dependencies
  (#2426–#2429); a further doc/baseline/tech-debt cleanup batch closed
  (#2558–#2561).

Net: tests 4372 → **4532** (+160, 132 ignored unchanged), full workspace
green, zero new warnings; Rust total LOC ~353 415 → **~368 673** (+15 258);
source files 793 → **859** (738 → 803 outside `tests/` dirs); workspace
members unchanged at 27; ~95 issues closed. Bench-of-record (`28155b79`,
2026-08-04) is now **79 commits stale** — folding Session 63's 37-commit
drift (R6a-stale-19, filed but not re-run) with this session's 42 more.
Unlike Session 63, this session landed real renderer-hot-path changes
(fragment/compute shader edits, BLAS/TLAS acceleration-structure code,
per-frame draw-recording changes) — R6a-stale-19 is amended in place
(per its own fold-don't-duplicate instruction) rather than closed, now
flagged higher-urgency for a re-run at the next opportunity.

---

## Session 63 — "Inception": Renderer audit bug-bash, exterior streaming resumability, save/load registry completeness, sandboxed mod runtime, and a 36-issue NIFAL dedup/doc sweep  (2026-08-01 → 2026-08-07, `b00a8902..03be068d`, 95 commits)

A long, multi-threaded session with no single planned arc: a 2026-08-02
renderer audit drove the largest chunk of work, exterior streaming picked
up a resumability + telemetry pass aimed at Session 62's flagged
large-cell frame-time spikes, save/load extended its component-registry
completeness sweep, a new sandboxed mod-runtime crate landed, and the
standing NIF/NIFAL audit cadence closed roughly 60 more issues — the last
36 via nine back-to-back four-issue `/fix-issue` batches at session end.
`/session-close` caught one stale audit-skill path
(`audit-tech-debt/SKILL.md`'s `import/tests.rs` mention, stale since
#2311's split) and fixed it as part of this close.

- **Renderer correctness bug-bash (fog/shadow/RT, ~20 issues).** Water
  caustics refract through the wave-perturbed normal (#2223); fire-refraction
  proxies no longer occlude shadow rays (#2224); skinned RT hit normals
  reconstruct from deformed geometry, not rest-pose (#2219); NIF light
  kind/direction/cone finally wires through to `GpuLight` (#2205);
  height-fog anchors to ground height instead of camera eye height (#2225);
  a stale exterior `SkyParamsRes` no longer leaks into interiors (#2226);
  fog-volume cluster constants moved onto `shader_constants_data.rs`
  (#2229) with boot density-noise cached (#2231) and a GLSL/Rust lockstep
  test added (#2228); shadow-projection flags route through a per-game
  canonicalization boundary (#2250); Starfield's packed bitangent sign
  normalizes to exactly ±1 (#2246); the Cornell RT harness gained real
  fog/fire-refraction coverage (#2248/#2249); and the dims-9-12
  renderer-audit batch (#2234–#2237) closed that sweep's remainder.
- **Renderer/GPU tech-debt splits.** `CompositeParams` assembly,
  `sample_scalar`/`sample_color` keyed-lerp, `record_post_passes`, and
  `build_tlas` each extracted into focused helpers (#2255/#2260/#2258/#2259);
  `crates/hkx` added to the audit crate roster (#2261).
- **NIF/material audit fixes.** Oblivion packed-mesh winding now respects
  the authored triangle normal (#2193); FO3/FNV fire-refraction mirrors
  into canonical `MaterialInfo` (#2321); six `BSLightingShaderProperty`
  scalars landed on canonical `Material` (#2284); `BSSegmentedTriShape`'s
  segment loop is now `check_alloc`-bounded (#2329); `has_material_data`
  is no longer misread as specular authorship (#2352); BA2 DX10 chunk
  sizes are capped (#2356); plus doc/gating fixes for `nif_stats`
  histograms (#2323), legacy texture-clamp consumption (#2328), and a
  four-issue bundle on `material.ior`/sky bloom/MLP shadow mask/caustic
  dither (#2232/#2233/#2238/#2239).
- **Scripting/AI fixes.** `MoveTo` gives up cleanly on an unresolvable
  actor (#2287); `WaitForActors3DLoaded` retries are wait-time-capped
  (#2288); interior spawns ground on walkable surfaces; ragdoll activation
  stabilized; NPC `parent_part` tagging scopes only the newly attached
  subtree (#2276).
- **Save/load registry completeness (M45 hardening, 8 commits).**
  `TwoStateActivator`, `ScriptVariables`, `ActorControlState`/
  `PlayerControlState`, `RigidBodyData` (#2379), `RumbleOnActivate`
  (#2382), `Material` (#2378), `FragmentExecutionQueue` (#2381), and the
  MQ101 fragment-effect trio (#2380) registered with `SaveRegistry`, plus
  a completeness guard past NPC-spawn-stamped state (#2295). M45 was
  already feature-complete (Session 45/46); this closes gaps the
  registry-completeness check surfaced.
- **Exterior streaming: resumability + perf + telemetry (8 commits).**
  Readiness checks/logging, boundary-crossing telemetry, resumable
  (cooperative-yield) cell loading + precombined-mesh spawning, unload
  phase timings, and batched despawn/registry-teardown — aimed at the
  large-cell frame-time spikes Session 62 flagged as open.
- **New feature: sandboxed mod runtime.** A draft requirements doc for
  sandboxed linked mods preceded `crates/mod-runtime` (`9f619355`), a new
  workspace member.
- **Roadmap planning: M61 wet-surface system.** Added as a new Tier-8
  milestone (surfaced while fixing #2240), extended same-session with
  procedural snow and Fallout radstorm accumulation variants — the
  radstorm trigger signal is flagged as an open research question, not
  guessed. Planning only, no implementation.
- **NIFAL/NIF-parser audit sweep — 36 issues via nine `/fix-issue`
  batches (2026-08-06/07).** Stale doc citations after module splits
  (collision resolver paths, GpuInstance/GpuMaterial byte sizes, a false
  BSDynamicTriShape rationale); dedup fixes (strip-to-triangle destrip
  unified across 3 sites — #2298; particle emitter override-folding
  unified into its declared boundary — #2300; `clamp_sign`/keyed-lerp/
  animation-discriminator duplication removed); and two real correctness
  fixes — **#2283**, a regression of closed #1207 where
  `BsTriShapeKind::MeshLOD`'s parsed LOD cutoffs were discarded on every
  real parse (fixed at the source, tests rewritten to drive the real
  dispatcher instead of unreachable hand-built fixtures), and **#2285**,
  hardening `finish_trimesh`'s collision bounds-check so a corrupt NIF can
  no longer splice two unrelated geometry buffers via a cross-buffer index
  that only resolves after a later buffer merges in.

Net: tests 4186 → **4372** (+186, 132 ignored unchanged), full workspace
green, zero warnings; Rust total LOC ~340 505 → **~353 415** (+12 910);
workspace members 26 → **27** (+`crates/mod-runtime`); ~97 issues
referenced, most closed. Bench-of-record refreshed once mid-session
(R6a-stale-18 closed 2026-08-04 at `28155b79`) but drifted **37 commits**
stale by session end — flagged as R6a-stale-19 rather than re-run now,
since none of the post-refresh commits touch a renderer hot path; re-run
at the next renderer-touching session.

---

## Session 62 — "The Fog": Volumetric fog/GI, MQ101 cinematic vertical slice (SCEN/PACK-scene + Havok HKX), streaming resumability, ten-issue bug-bash  (2026-07-26 → 2026-08-01, `5f0220eb..7e068c7d`, 61 commits)

Four large threads ran in parallel rather than one planned arc. The renderer
picked up its biggest single-session feature push since the FSR work —
procedural volumetric fog, clustered local fog volumes, and a
material-aware bounded path-traced GI extension. Scripting shipped the
engine's first cinematic vertical slice: SCEN scene records and PACK
scene-package actions now have an ECS runtime, driving Skyrim's MQ101
cart-escape quest end-to-end, backed by a new from-scratch Havok HKX
packfile reader. Streaming picked up cooperative-yield machinery
(resumable NPC assembly, deadline-budgeted cell application) aimed at the
frame-time spikes large cells cause. And the standing audit cadence closed
ten numbered issues. `/session-close` itself caught four stale test
assertions — three `variant_pack_gating_tests` and one shader-contract
string match — broken by an intentional field-reuse refactor
(`bca0f127`) two days earlier and never updated; fixed as part of this
close (see Net).

- **Volumetric fog and GI.** A procedural froxel-grid volumetric fog pass
  with hybrid Z-slice distribution and temporal reprojection landed first
  (`5d362541`), then moved off ad-hoc constants onto physically-motivated
  density/extinction coefficients (`94ded998`). Clustered **local** fog
  volumes followed — per-volume density fields composited into the same
  froxel grid rather than a single global fog term (`733dff8f`), with
  particle-emitter selection and fog-volume handling streamlined together
  since they share spawn-time bookkeeping (`8a15b064`). The GI ray gained
  fog chromaticity so path-traced bounces pick up colored volumetric
  scattering instead of treating it as neutral density (`f8efde63`), and
  fog density volumes are now generated procedurally at boot instead of
  requiring an authored tileable texture (`5bfef7da`).
- **Shading and material fixes.** Parallax occlusion mapping landed with
  consistency fixes to material-hit resolution (`9ade7506`); light
  visibility gained structural per-light visibility flags and a
  `SHADOW_MASK_STRUCTURE` definition for shadow-casting classification
  (`0888c5f9`, `28c43975`, `3b922734`). Material texture handling was
  reworked alongside cubemap support (`80682517`, `bca0f127`) — the same
  change that made `multi_layer_envmap_strength` alias the shared
  `env_map_scale` field for every material kind, not just kind 11 (a
  deliberate reuse the comment at the call site explains; the three
  gating tests asserting the old kind-11-only behavior were stale, not the
  code). Water reflection rays were fixed to actually reflect the surface
  they hit rather than a fixed direction (`ae3fa9c7`), with ray-hit
  reconstruction and material sampling optimized alongside (`5d8bb982`).
  A new fire-refraction material kind shipped (`24e5cb6a`) together with a
  fix preserving scene content under fire-refraction proxies that had been
  overwriting it (`9bedceee`); the combined caustic decode in
  `composite.frag`, dropped by an earlier refactor, was restored
  (`4d7abd28`). GPU-contract docs (`shader-pipeline.md`,
  `memory-budget.md`) were refreshed to match (`0d225f0f`).
- **MQ101 cinematic vertical slice (M47.2).** SCEN records got a full ECS
  runtime — `SceneRegistry`, `ScenePlayer`, `ActiveSceneAction`,
  `SceneActorBindings`, and a playback system driving scene actions and
  external-completion signals (`6df3bad8`) — followed by a quest-startup
  system so engine-defined quests auto-start scenes off `QuestStageState`
  (`9e27220b`). PACK scene-package actions (the mechanism MQ101 uses to
  drive the cart NPCs) got their own runtime: `PackageRegistry` +
  `PackageTargetRegistry` + `ScenePackageCommand` + a lifecycle system
  gating completion on scene-phase conditions (`022cf421`). New fragment
  effects landed in sequence to cover the quest's actual script content —
  two-state activator + `StartScene`/`StopScene` (`583a349a`), further
  scene-management/activation effect types (`5f7296ab`), player
  control-state effects (`f1321893`), `EquipItem` (biped-slot-mask
  catalog) and `TetherToHorse` (cart-to-horse pose preservation)
  (`64d4e10c`), and the cinematic-specific set — `PlayIdle`,
  `SetVehicle`, `SetMotionType`, `SetSittingRotation`, `ExitCart` — plus a
  `FragmentExecutionQueue` for latent-wait sequencing across fragment
  steps (`0ff8612b`, `7e068c7d`). Backing all of it, `crates/hkx` shipped
  from scratch: a minimal safe reader for Skyrim's 64-bit Havok 2010
  packfiles, decoding `hkaSkeleton` and both static and
  spline-compressed `hkaSplineCompressedAnimation` tracks with no
  behavior-graph execution (`02c24e4f`, streamlined `714b06df`) — wired
  into the animation asset provider to install the MQ101 cart-idle catalog
  from real game data when available. A conformance probe cross-checks the
  whole chain against quest and asset data (`751670ae`), and the
  now-superseded hardcoded `ScriptRegistry` boot registration was retired
  in favor of the live `.pex`/`.psc` recognizer path (#2191, `09069aff`).
  **This is a scoped vertical slice, not general NPC animation** — the HKX
  reader currently drives one curated cinematic catalog, and the ROADMAP
  "Havok `.hkx` animation not yet decoded" framing (Tier-5 prose) needs
  updating to reflect that *some* Havok animation now decodes, not that
  general AI-package locomotion animation exists.
- **Streaming resumability.** Large-cell frame-time spikes got three
  independent mitigations: resumable NPC assembly breaks per-actor NIF
  loading into independently-resumable units instead of blocking until a
  whole actor finishes (`9bf4c493`); `FrameTimeBudget` +
  `StreamingCellApplyJob` make cell application (NIF finalization, terrain
  setup, REFR spawning) deadline-bounded and cooperative across frames
  instead of running to completion in one (`9926fa50`); and
  `LodReconcileInput`/`LodWorkBudget` give terrain/object/placement LOD
  streaming a single shared, closest-first work budget instead of three
  independently-greedy passes (`484893de`). Exterior cell entry now loads
  the foreground first so the player-visible area populates before
  background LOD rings compete for the same budget (`67081437`).
- **Materials and NIF import.** Texture roles are now unified across games
  in one place rather than resolved per-game at each call site
  (`1d94eb24`), with a broader material-handling refactor plus its own
  audit pass (`88aa3339`) and a follow-up refactor scoped to the NIF
  import pipeline specifically (`05d68926`, comment fix `c8c8a834`).
- **Ten-issue bug-bash + tooling.** #2202 (Skyrim vestibule floor-collider
  gap) census'd the spawn column when the floor probe misses (`6b5d60ec`)
  and the door-spawn floor ladder was extended to reach the real cell
  floor and threshold (`a88eab6e`), advancing the RT-1 grounding tracker
  (doc correction `f905ea5a`). Also closed: #2197 (`draw_frame`'s FSR +
  camera-delta blocks extracted for readability, `afe3816a`), #2193
  (NiTriStrips de-stripper de-duplicated, collision winding pinned,
  `a4c11bfb`), #2181 (save-guard `serde(default)` made key-position
  independent, `8709e12d`), #2164 (8 remaining renderer LOW-bundle
  findings, `09c1b6db`), #2161 (decision recorded: accept the main-pass
  shader cost from Session 61's investigation, `87c93b8e`), #1942
  (`--cornell-sun` exterior RT-harness variant, `87217b62`), #1856
  (FO3/FNV-vs-Skyrim water-shader split documented and pinned,
  `595a1898`), #1849 (WRLD `NAM3`/`NAM4` LOD-water fields + `OFST` offset
  table parsed, `560c6741`), and #1848 (superseded save/load requests now
  reported instead of silently dropped, `997c2418`). Scaleform gained
  input routing for winit-driven menus (`3ea5e275`). Three specialist
  subagents (`ecs-specialist`, `legacy-specialist`, `renderer-specialist`)
  were added to the project's `.claude/agents/` (`db625997`), and a
  runtime-telemetry audit + the R6a-stale-17 bench closeout correction
  were filed (`0a3e0da5`, `c29824fa`).

Net: tests 3965 → **4186 passing** (+221; includes the 4 stale assertions
`/session-close` fixed), 132 ignored (unchanged). Rust source lines
(`src/` dirs) ~298 673 → **~321 724** (+~23 051); total incl. tests
~319 555 → **~340 505** (+~20 950). Workspace members 25 → **26** (new
`crates/hkx`). Open issue directories 2078 → 2087. **Bench-of-record is
now 59 commits stale** (record at `3a02b02d`, 2026-07-26) — past the
30-commit gate, and this session's renderer work (volumetric fog, GI,
water, POM, shadows) is exactly the kind of change the gate exists to
catch; filed as R6a-stale-18, not yet re-run.

## Session 61 — "The Flash": FSR 3.1 phases 5–7 + default flip, Scaleform host bridge (R4 closed), two regressions caught by measurement  (2026-07-24 → 2026-07-26, `98a0fd7a..3a02b02d`, 43 commits)

Three planned threads and one unplanned. The planned ones: finish the FSR 3.1
integration plan through phase 7, continue the Scaleform bridge that R4's
decision unblocked, and run the standing audit cadence. The unplanned one is
the session's most useful outcome — refreshing the bench-of-record as part of
the FSR default flip immediately surfaced a ~2.2× frame-time regression that
had been live and unmeasured for ~80 commits, which is precisely the failure
mode the staleness tracker exists to catch. A second regression surfaced the
same way: a routine parse-rate re-measurement caught a Starfield archive that
had silently collapsed from 100% to 6.10% four days earlier.

- **FSR 3.1 — phases 5 through 7, now the default.** Dispatch-failure
  survival instead of a dropped frame (`f9a42e07`), a GPU timer bracket around
  the upscale pass (`71068d05`), provider-version + SDK working-memory
  telemetry (`8d0d170c`), the reactive and transparency-and-composition masks
  (`f6d10838`), runtime upscaler switching (`b3c92ef7`), and a pinned/reported
  FP16-vs-FP32 shader permutation (`443e55b0`). Quality-gating infrastructure
  landed alongside: deterministic frame-indexed `--bench-camera` paths
  (`e9929068`) — necessary because temporal reconstruction only misbehaves
  when the camera moves and neither the fly camera nor the character rig runs
  headless — then an SSIM matrix over those five paths (`227b331b`), extended
  to real game content rather than only the redistributable Cornell scene
  (`1fbfaabd`). Phase 7 flipped the default to FSR Quality (`5c7acfe2`) with
  `--upscaler taa` retained, and the presentation pass got its own timer
  (`e153b50c`). Carried scope unchanged: FP32 permutation unexercised, and
  two phase-4 items (transparency split, UI-after-upscale) still open.
- **PERF-REGRESSION-6c56e311 — found, root-caused, deliberately not "fixed".**
  The phase-7 bench matrix put Prospector at 68.5 FPS against the 145.1
  recorded eight days earlier; a same-machine rebuild of the old commit
  reproduced 149.6, ruling out environmental drift (`14905392`). `git bisect`
  named `6c56e311` (2026-07-19) and a per-file SPIR-V swap narrowed the whole
  cost to `triangle.frag` — not the volumetrics pass the commit is named for
  (`0b8cd46b`). Two deliberate visual features account for it: glass-aware
  `traceShadowTransmittance` (~45 FPS) and the GI ray becoming a bounded path
  tracer (~24 FPS). Left open as a **quality trade-off with a measured knob
  table**, not a bug: a `SHADOW_MASK_SOLID` TLAS-bucket mitigation measured
  +6% but shifted 0.336% of pixels against a 0.000% noise floor, so it was
  rejected under the project's own rule that an invisible-to-`cargo test`
  renderer change needs RenderDoc or a revert. Filed as #2161 so the decision
  is tracked outside ROADMAP prose. The investigation also found the shipped
  `triangle.frag.spv` at `6c56e311` could not be rebuilt from its own
  committed GLSL — so `scripts/check-shader-artifacts.sh` plus a CI job now
  reject either an unbuildable shader tree or source/binary drift (`ca7a4e0e`).
- **Scaleform host bridge — R4 closed, M48 advanced.** A bidirectional
  `ScaleformHostBridge` with `ScaleformProfile::{SkyrimAvm1,Fallout4Avm2}`
  (`58e14e04`) closed R4 on pinned Ruffle plus ByroRedux-owned host profiles.
  M48's first slice corrected the Skyrim `GameDelegate` contract the bridge had
  wrong — the ExternalInterface method name *is* the host method, the numeric
  request ID is argument 0, and replies re-enter ActionScript through the
  registered `respond` callback rather than the call's return value — and
  pinned 74 SkyUI call-site methods, 12 of them callback requests
  (`631765c7`). Fallout 4 needed a separately recovered protocol rather than
  Skyrim's: its menus expose native objects to AVM2, so the `BGSCodeObj`
  lifecycle and method catalog were reconstructed and an ABC forwarding
  adapter injected (`b94aaa85`), later grown to 138 installed-corpus methods
  with `onCodeObjDestruction` acknowledgement (`3a02b02d`). Relative resources
  now resolve through BSA/BA2 providers via a `ScaleformNavigator`
  (`f69c0fd6`).
- **Audit bug-bash (~30 findings across five dimensions).** A tech-debt audit
  over the 110 commits since 2026-07-16 (`7facffd3`) plus concurrency,
  performance and resource-lifecycle legs. Concurrency: CI was *swallowing*
  the guards it was supposed to enforce — the only job that boots the real
  engine never set `BYRO_LOCK_ORDER_CHECK=1` and captured its bench exit code
  with `|| true` (#2137/#2138, `734a0f99`); four AI-package procedures held
  `PhysicsWorld` across a `GlobalTransform` read, a live ABBA risk
  (`8a5feafe`). Renderer: two failure arms left descriptors naming destroyed
  views that the shader samples ungated (#2141/#2142, `8e0e2cf9`); the FSR
  record path became infallible so an error could no longer skip
  `queue_submit` *and* `mark_frame_completed` (#2146, `4ce97f87`); three FSR
  resource-lifecycle gaps closed (#2156/#2157/#2158, `c881b4c8`); and the 30
  `unsafe` blocks the presentation pass added without SAFETY comments were
  documented, un-breaking a clippy-only CI gate that `cargo test` cannot see
  (`b0d331af`). Perf: particle indirect grouping restored after a glass fix
  that was correct in isolation re-broadened the two-sided split (#2165,
  `8e55a714`),
  skinned-vertex output narrowed 104 B → 12 B per vertex (#2170, `22798ecc`),
  per-frame scratch amortised and allocator leaks plugged (`dd1ef6fa`).
  Correctness: `camera_cut` stopped misfiring on ordinary movement and grid
  crossings — it had been forcing the new FSR default into a permanent
  single-frame reset (#2159, `11ae4a35`); a truncated `.psc` could spin the
  Papyrus parser at 100% CPU forever (#2185, `45740e6b`); `SeatReservations`
  was cleared once per cell, releasing seats still physically occupied
  (#2147, `0dcb71b7`). Plus cell-loader/collision consolidation
  (#2063–#2066, `61b0cea7`), four ESM record-parser de-duplications
  (#2068–#2070/#2075, `1a000e35`), an FO4 alpha-test threshold seed (#2091,
  `90d1e76a`), FSR doc-drift reconciliation with 9 stale audit path refs
  (`2cb86be5`), and a rustfmt sweep (`83062741`).
- **Starfield parse-rate regression caught in-session.** #2105's undocumented
  2-byte `BSWeakReferenceNode` gap had been gated on `SF_FORM_ID` (173) on the
  assumption that the gap and the per-entry formID correlate. They don't:
  vanilla `Meshes02` is uniformly bsver 173, carries the formID and *not* the
  gap, so the skip read the water-ref count late and ran past EOF — 93.9% of
  that archive silently dropped to `NiUnknown` between 2026-07-21 and
  2026-07-25, the mirror image of the bug #2105 fixed. The gap now has its own
  `SF_WEAK_REF_GAP = 175` constant; three bsvers are attested and all three
  differ (`e3b9b115`). The follow-up re-measurement (`f8d6ae87`) also
  corrected a bad search from the fix commit — Starfield *was* installed, under
  the project's own `DEFAULT_GAMES_ROOT`, which had gone unchecked — restoring
  `Meshes02` to 100.00% (7552/7552) with MeshesPatch's documented 6-file
  residual unchanged.
- **New tool** — `tools/texture-upscale` (`5c3729d6`): offline reference-guided
  texture-set upscaling. Ordered loose/BSA/BA2 sources, conservative
  `_n`/`_g`/`_s`/`_m`/`_p` companion discovery, editable TOML manifests, an
  external ESRGAN-family reference pass, joint-bilateral companion upsampling
  with normal renormalisation and alpha preservation. Live FNV discovery finds
  3,127 sets. Remaining work tracked under Open — Misc.

Net: tests 3826 → 3965 (+139); src/ LOC ~290.3K → ~298.7K (+~8.4K); +1
workspace member (`tools/texture-upscale`). No bench re-run — bench-of-record
advanced to `e153b50c` mid-session by the phase-7 matrix, now 28 commits stale
with four measured-path changes on top of it (R6a-stale-17). Two regressions
closed or characterised that only measurement would have found; R4 closed.

---

## Session 60 — "Speed": FSR 3.1 upscaler (phases 1→4/5), exterior terrain collision, RT correctness  (2026-07-21 → 2026-07-23, `c8dbba93..33d6a18e`, 18 commits)

Two drivers. The larger was standing up AMD FidelityFX Super Resolution
3.1 in upscaler-only mode behind a narrow FFI boundary, executed against
an approved written plan; the smaller was a run of correctness fixes
surfaced by actually driving real content on-device (an FO4 interior and
a small FO3 exterior) once a stale NVIDIA driver was rebooted and the RTX
4070 Ti reappeared to Vulkan.

- **FSR 3.1 integration** — approved plan doc ([`docs/engine/fsr3-upscaler-integration-plan.md`](docs/engine/fsr3-upscaler-integration-plan.md)); vendored, pinned Vulkan upscaler SDK as new workspace member `crates/fsr3-sys` (`c4b070a7`) behind an upscaler-only FFI boundary (`34e26ca8`, no frame-generation symbols). Execution phases 1–3 complete: typed `--upscaler`/`--fsr-quality` config + `FrameExtentSet` render-vs-output extent model (`5de7371e`/`0886d4ab`), FSR-preset mip-biased bindless samplers (`26041f3a`), and the temporal input contracts — deterministic jitter/reset state, previous rigid-instance motion history (`33d9a468`), motion adapter, the shared `signal_temporal_discontinuity` reset dispatcher, and the 1×1 exposure producer wired end-to-end into the composite tonemap (`012dc187`). Phase 4/5 began landing: output-resolution presentation pass + `frame_upscaler`/`presentation` modules (`33d6a18e`) and a directional-light/shadow-contract refactor (`8961fbdd`). TAA remains the functional default; no user-visible FSR upscale yet.
- **Universal settings registry** — settings registry + UI integration (`d4cc88ac`) underpinning the runtime upscaler selection.
- **GPU selection** — discrete-GPU preference key (`b36c5043`): among suitable devices a discrete GPU always outranks integrated/CPU. Fixes the exterior startup crash where the engine picked the AMD iGPU, the GNOME compositor couldn't import its dmabuf (`SURFACE_LOST_KHR`), and the run died — a symptom that only appeared once the RTX's Vulkan ICD came back after a driver-mismatch reboot.
- **RT correctness** — skinned BLAS no longer built over non-RT-capable meshes (`16c0b625`): `GpuMesh` records the `rt_enabled` it was uploaded with, and the skinned refit path skips meshes without it, matching the static path. Closes a real `VkBufferDeviceAddressInfo`/`vkCmdBuildAccelerationStructuresKHR` spec violation (30 validation errors → 0 on FO4 `RailroadHQ01`).
- **Exterior terrain collision** — LAND tiles now go through the same collider synthesis as every other static mesh via a shared `spawn_trimesh_collider_ghost` helper (`bad8619a`), rather than a bespoke heightfield subsystem. Gamebryo's interior-bhk / exterior-heightfield split is an engine artifact, not a data property; unifying it fixed the player falling through the world at spawn (FO3 `megatonworld`: "NO floor found" → grounded at frame 0).
- **Scripting/audit** — remaining scripting/quest audit findings closed (`6b986478`); issues #2126–#2130 filed (`1bf2a315`).

Net: tests 3785 → 3826 (+41); non-test LOC ~285.4K → ~290.3K (+~4.9K); +1 workspace member (`crates/fsr3-sys`). No bench re-run — bench-of-record `8a668eff` now 74 commits stale (tracked by R6a-stale-16). New known issue: exterior surface shading produces Inf/NaN (white-out on FO3 exteriors), isolated by exposure bisection, not yet root-caused.

---

## Session 59 — "The Bourne Identity": M47.2 quest aliases + object-targeting effects, renderer surface-ID/light-animation quality pass, audit bug-bash  (2026-07-20 → 2026-07-21, `dfcf74c1..c2336ee1`, 16 commits)

Three threads running in parallel rather than one driver: continuing
M47.2's scripting vertical slice into quest aliases and object-targeting
effects; a same-day renderer audit triggered by two feature refactors
(stable surface ID, canonical light-animation flags) that turned up real
bugs before the day was out; and the standing audit-bug-bash cadence
closing 20 more tech-debt and audit findings across NIF, ESM, and the
Vulkan renderer.

- **Quest scripting (M47.2)** — Phase 0 of the QUST alias system shipped:
  `ALST`/`ALLS` decode plus a runtime alias-fill pass for dynamic content
  targeting, cross-validated against real ESM files and catching a spec
  error in `ALFI` along the way (`a2bdbab8`, `f967aa0f`). New
  `Effect::AddItem`/`Effect::MoveTo` object-targeting effects (plus an
  `ObjectRef` resolver) let quest fragments manipulate object inventories
  and positions, threading a `World` reference through `apply_effect`/
  `apply_effects` for entity resolution (`97bc3b94`). VMAD's
  scripts-section now registers for property-targeted effect resolution,
  wiring the new effects into the existing fragment pipeline (`ece712ba`).
- **Renderer — stable surface ID + light animation, audited same-day** —
  `GpuInstance`'s unused padding became a stable per-entity surface ID,
  replacing the draw-index-keyed TAA/SVGF disocclusion check with real
  identity across frame reordering; a new thin-glass material flag
  distinguishes occluding from non-occluding glass (`883f57cd`).
  `canonical_light_animation_flags` decodes game-specific `LIGH`
  animation bits into shared behavior, separating `LightFlicker`'s source
  flags from runtime state, and glass IOR/surface-behavior consolidated
  into `DEFAULT_DIELECTRIC_IOR`/`GLASS_SURFACE_BEHAVIOR` (`41eedfe1`). A
  same-day audit of both refactors (`docs/audits/AUDIT_RENDERER_2026-07-20.md`)
  found 6 real issues and fixed them same day: `caustic_splat.comp` read
  an unrelated or out-of-range instance-SSBO slot for every opaque pixel
  because it derived the index from the mesh-ID without checking the
  alpha-blend marker bit the surface-ID refactor had repurposed
  (#2116/#2117/#2119, `2cd44502`); `LIGHT_FLAG_PULSE_SLOW` was defined as
  `0x400` — actually Shadow Spotlight in both Skyrim's and FO4's `LIGH`
  layout per xEdit/F4Edit — instead of the real `0x100`, so every
  non-FO4 game slow-pulsed its shadow-spotlights while genuine
  Pulse-Slow lights never animated anywhere; fx-light meshes
  (fxlight/fxlightrays/fxfog) never attached `LightFlicker`, silently
  dropping authored flicker/pulse; and `spawn.rs` had hand-duplicated
  `attach_light_flicker_if_needed`'s body instead of calling the shared
  helper (#2118/#2120/#2121, `7b587a86`).
- **Tech-debt / audit bug-bash (20 issues)** — split the 4808-line
  `draw.rs` into `geometry_pass.rs`/`post_passes.rs`/`skinned_blas_refit.rs`
  (draw_frame moved verbatim, no barrier reordering); deleted the fully
  dead `ShaderFlags`/`NifStream::variant()` chain; fixed RL-03, where the
  exterior sun's ambient fill had no `lightType` gate despite its own
  comment promising point/spot-only, giving every exterior fragment an
  unshadowed, N·L-ignoring ambient term that bypassed RT shadows; and
  corrected 4 stale entries in shader-pipeline.md
  (#1857/#1897/#1914/#1915, `9a9a4c5d`). Fixed a CFG `block_key`
  staleness bug in backward-jump handling (real-world unreachable but a
  hardening gap on the untrusted VMAD-attach path); wired
  `RunOn::Reference` in the condition evaluator to the already-existing
  `resolve_entity_by_global_form_id` resolver — every "Run on: Reference"
  CTDA had silently and permanently evaluated false; fixed the
  quest-fragment cascade re-queue guard comparing against the wrong
  stage variable; and gave `parse_state`/`parse_group`/`parse_struct`
  their own per-child error recovery so one bad function no longer
  discards an entire sibling-populated `State` block
  (#2122/#2123/#2124/#2125, `cacc9935`). Fixed two Starfield doc-rot
  comments, a real archive-loading gap (two-digit zero-padded mesh
  series like `MeshesPatch01.ba2` weren't auto-loading siblings 02-09),
  and a real NIF parser bug (`BSWeakReferenceNode` missing an
  undocumented 2-byte gap on Starfield, truncating 325 of 29,849 real
  files) (#2104/#2105/#2106/#2107, `b7e0318f`). Split the 1008-line NIF
  material-property walker into `dedicated_shader.rs`/
  `legacy_properties.rs` and the 949-line, 110-arm ESM dispatch table
  into 8 per-domain files; deduped a hand-rolled Z-up→Y-up swizzle onto
  the canonical `zup_to_yup_pos` helper (#2059/#2060/#2061/#2062,
  `aa377d14`). Added `image_barrier_general_write_to_read` and
  `write_combined_image_sampler_at` descriptor/barrier builders,
  swapping 9 hand-rolled call sites across 5 compute passes and the
  bindless texture registry onto them; migrated the last 3 compute
  pipelines (caustic/TAA/SVGF) off a long-lived `shader_module` field
  onto the shared immediate-free `create_compute_pipeline` helper; and
  fixed a decimal-MB/binary-MiB arithmetic mismatch in a VRAM-budget
  comment (#2071/#2072/#2073/#2074, `c2336ee1`).

Net: tests 3738 → 3785 (+47); Rust LOC (non-test) ~282 661 → 285 396
(+2 735); source files 696 → 711 (+15). Bench-of-record unchanged at
`8a668eff`, now 55 commits stale (R6a-stale-16 still open) — this
session's renderer touches are structurally-equivalent refactors
confirmed byte-for-byte by the unchanged test suite, not logic changes,
so they don't independently re-trip the threshold, but the standing
breach is still unresolved.

---

## Session 58 — "Shine": Renderer quality pass (ReSTIR spatial close-out, TAA/glass/volumetrics/decals) + audit bug-bash  (2026-07-18 → 2026-07-20, `42cf7641..86035f51`, 21 commits)

Split roughly evenly between a renderer-quality pass and the standing
audit-bug-bash cadence. On the renderer side, several shading paths that
had been carrying known rough edges got real fixes rather than further
deferral: TAA's history reprojection had no way to tell a moved surface
from a static one, so it gained octahedral-normal surface validation and
bounded history accumulation to kill ghosting; ReSTIR-DI's spatial-reuse
fusion — already implemented but never reflected in the roadmap table —
got its M37.3 entry formally closed alongside independent
temporal/spatial debug gates and a new Cornell + FNV renderer-evaluation
harness to make future shading changes measurable. Glass and
volumetric/water shaders got alpha-blending and ray-precision passes, and
the `Vertex` struct grew a full RGBA color channel to back a new decal
system. On the audit side, a fresh zero-CRITICAL/HIGH performance audit
(9 dimensions) found only audit-generated residue and its five findings
were fixed same-day, while a parallel doc/traceability sweep drained more
of the standing FNV/FO3/Oblivion/Starfield/NIF-doc backlog.

- **Renderer shading fixes** — TAA surface-validated history + bounded
  accumulation to prevent ghosting (`e5d02f83`); ReSTIR-DI M37.3 closed
  out in ROADMAP as fully landed (spatial fusion + independent
  temporal/spatial debug gates) with a new Cornell + FNV
  renderer-evaluation harness (`e414249f`,
  `docs/engine/renderer-evaluation.md`); glass alpha blending +
  `GLASS_RAY_BUDGET` increase (`a09d2b76`); volumetric point/spot
  in-scattering switched from uniform ambient glow to wall-occluded
  local shafts, plus water RT closest-intersection precision
  (`6c56e311`); `Vertex.color` widened `vec3`→`vec4` (26 floats / 104 B)
  and `IsDecalMesh` + decal alpha blending introduced (`cd2b5fe4`,
  `388b9969`).
- **Performance audit bug-bash (2026-07-19 audit, #2111–#2115)** —
  streaming worker no longer re-parses the full NIF header just to read
  `bsver` (#2111); `skin.coverage` counters reset moved above the
  framebuffers-empty guard so a bailed frame doesn't retain stale data
  (#2112); pending stream requests now cancelled via
  `stale_pending_coords` when their cell leaves `radius_unload` before
  the parse completes, instead of spawning-then-immediately-unloading
  (#2113); dhat geometry-bound fixtures gained a real 16-vertex FO4
  `BSTriShape` case so the packed-vertex allocation loop actually runs
  under CI (#2114); per-frame telemetry `format!` strings gated behind
  the existing 1 Hz check (#2115).
- **Standing audit/doc backlog** — Starfield CDB provider replaced a
  retained multi-GB instance-tree parse with a header-only
  `probe_header` + `peek_magic` reject, and hardened
  `read_primitive_string` NUL-truncation (#2100–#2103); two genuine
  Vulkan descriptor leaks on constructor error paths fixed
  (`TextureRegistry::new`, scene-descriptor creation — #203 RL-13/RL-14);
  `load_references` finished its TD1 split (~1015→635 lines) via a new
  `spawn_synth_child` + `RefLoadAccum`/`CellLoadCtx` extraction
  (#2055–#2058); FNV/FO3/Oblivion doc and traceability fixes
  (#1982–#1984, #2081/#2082/#2087/#2088); `nif-parser.md` brought back in
  sync with the live `NifVariant` doctrine and dispatch-arm counts
  (#2005–#2008); `BsOrderedNode.alpha_sort_bound` now converts Z-up→Y-up
  at extraction like every sibling position field (#2008/`6e5b0518`).

Net: tests 3708→3738 (+30), Rust src LOC ~280 945→282 661 (+1 716),
total LOC ~296 514→298 365 (+1 851), open issue dirs 1972→1983 (+11).
Bench-of-record unchanged (`8a668eff`, R6a-stale-15) but now 38 commits
stale with real shader changes landed this session — flagged as
R6a-stale-16, re-run recommended next session.

---

## Session 57 — "Homeward Bound": M42 AI-behavior rollout (Wander→Patrol) + audit bug-bash + CI recovery  (2026-07-15 → 2026-07-18, `7b1fefac..b5e38c22`, 42 commits)

Picked up the NPC-liveliness arc where Session 56 left it — Sandbox could
only make an actor sit — and gave six more PACK procedures a runtime, each
reusing the last's locomotion/target-resolution machinery rather than
forking it. In parallel, drained a large tail of the standing audit
backlog (~35 issues across NIF, renderer, scripting, and save/load), landed
the project's first external community PR, and discovered — then fully
resolved — that both CI jobs guarding the main branch (`cargo clippy -D
warnings` and the ABBA lock-order detector) had been silently red for the
prior ~10 pushes.

- **M42 AI package behaviors, Wander through Patrol** — CTDA condition
  gating (M42.2, package selection now evaluates through the M47.1
  evaluator, fail-open on out-of-catalog functions) and per-marker seat
  reservation for multi-seat furniture landed first. Then six procedures in
  sequence, each the first runtime for its `PROCEDURE_*` value: **Wander**
  (M42.3, `097371b5`) — the engine's first NPC locomotion of any kind,
  ground-snapped straight-line walk with deterministic SplitMix64
  target/pause picking; **Travel** (M42.4, `4af8efec`) — reuses Wander's
  locomotion via an extracted `step_toward` helper, first procedure to
  attempt live `NearReference` resolution via `resolve_entity_by_global_form_id`;
  **Follow** (M42.5, `99c6b05a`) — first `PTDT` ("Target Data") decode in
  the codebase (0%→verified against the same xEdit reference as PLDT/PSDT),
  re-resolves its target's live `GlobalTransform` every tick instead of
  freezing a destination; **Escort** (M42.6, `923df40c`) — needed no new
  sub-record decode, combines `PTDT`+`PLDT` into a collect-then-lead state
  machine; **Guard + Patrol** (M42.7/8, `aaed1503`) — Guard holds an anchor
  and leashes back when displaced, Patrol has no route data to decode
  anywhere in this codebase so it aliases Wander's phase-transition state
  machine verbatim. All six opt-in via their own `BYRO_*` env var. 7 of 17
  PACK procedures now runtime-backed; the remaining 10 are blocked on
  subsystems (combat, magic, dialogue, item-use) that don't exist yet, not
  just missing dispatch. See the M42 row in ROADMAP.md for the full trace.
- **Audit bug-bash tail (~35 commits, ~#1987–#2096)** — drained across NIF
  version-gating, BGSM metalness, water precision, GPU timer telemetry,
  texture-slot telemetry, doc-rot sweeps, and stale baseline refreshes.
  Notable fixes: NPC_/CREA embedded FormIDs were never remapped through
  `FormIdRemap` (`#1996`, `5de577b9`) — every multi-plugin load silently
  missed package/race/class lookups for non-base-plugin NPCs; the
  additive-blend sort key ordered `mesh_handle` before `depth_state`,
  the opposite of the opaque branch, doubling pipeline binds on mixed
  wireframe/fill content (`#1994`, `56019cdf`); `activate_ragdoll` leaked
  ~18 bodies + ~17 joints into the solver on every re-activation
  (`#2083`, `d60a62ee`); PACK `PSDT` schedule decode used one fixed byte
  layout for every game despite Skyrim+ growing the struct 8→12 bytes
  (`#2012`, `55ae73e2`); `misc/ai.rs` (2371 lines, 5 record families bundled
  together) split into `pack.rs`/`quest.rs`/`dialogue.rs`/`character.rs`
  (`#2054`, `4b891e86`) for the same one-family-per-file convention every
  other `misc/` sibling already followed; TES-family player-rig grounding
  at cell-load spawn (`#2013`/RT-1, `e2f75456`) is now partially fixed — a
  new `PhysicsWorld::cast_capsule_down` ground probe grounds Skyrim SE
  immediately at frame 0, but Oblivion's resting contact still reads an
  inverted surface normal, root cause not yet isolated.
- **First external contribution** — PR #2110 (`Dodothereal`) fixed
  `BSLightingShaderProperty`'s NIF-D5-01 parse gap (`#2002`), merged via
  `be7db86e`.
- **CI recovery** — both branch-protection jobs had been red for roughly
  the last 10 pushes with nobody noticing, since neither failure blocked
  local `cargo test`/`cargo check`. `cargo clippy --workspace -D warnings`
  had 22 lint errors spread across `plugin`/`renderer`/`nif`/`scripting`/
  the binary crate — most were invisible until the crate ahead of them in
  the dependency graph compiled clean again, since a clippy failure blocks
  clippy from even running on that crate's dependents. The ABBA lock-order
  detector (`BYRO_LOCK_ORDER_CHECK=1`) caught a real bug:
  `crates/physics/src/sync.rs`'s `collect_newcomers` acquired
  `RigidBodyData`/`RapierHandles`/`GlobalTransform` in a different relative
  order than `push_kinematic` — a genuine cross-thread deadlock risk if the
  scheduler ever ran both concurrently. Fixing that unblocked the rest of
  the suite (a panicking test stops recording further lock-order edges on
  its thread) and surfaced ~10 more instances of the same class of bug —
  component/resource pairs locked in inconsistent order between a
  production system and a test exercising it — normalized to each pair's
  established convention (`19703131`, `b5e38c22`).

Net: tests 3587→3708 (+121), Rust src LOC ~272 700→~280 945 (+~8 245),
source files 671→690 total (633→652 outside `tests/` dirs), bench-of-record
unchanged at `8a668eff` (16 commits stale, under the 30-commit refresh
threshold — no re-run needed this session).

---

## Session 56 — "Toy Story": M42 sandbox seating + M41.5 NPC idle variety + audit bug-bash tail  (2026-07-15, `c0b2d4e0..005ff563`, 28 commits)

Opened on the NPC-liveliness arc — giving spawned actors something to *do*
beyond standing in a T-pose — and closed out the M42 Sandbox seat behavior
end-to-end (PACK location decode → authored search radius → grounded
sit-enter pose), then spent the tail working through the ECS-core / audio /
renderer audit reports (2026-07-11 → 2026-07-14) as a low/medium-severity
doc-rot + correctness bug-bash, and finished with three source-cited
cross-cutting docs that pinned the drift those audits surfaced.

- **M42 AI-package Sandbox seating** — the `SandboxBehavior` / `Seated`
  components + `sandbox_seat_system` v0 ("sit in the nearest free chair,
  once", gated behind `BYRO_SANDBOX_SIT`) landed across the
  `feat/m42.0-sandbox-sit` branch (`6371cb0f` / `2f1a637b`, PR #1978). PACK
  `PLDT` (package location) is now decoded and verified against real
  `FalloutNV.esm` (`7d5e91db`), and the seat search uses each package's
  authored PLDT radius instead of a blanket guess (`17d55414`). The FNV/FO3
  sit *loop* clips carry no pelvis/root channel — actors floated — so the
  procedure now parks `AnimationPlayer` on the sit-*enter* clip's final
  grounded frame (M42.1, `c5dcad97`), plus schedule handling (`1c8fa7b4`).
  `NearReference`→live-entity center resolution was investigated and
  deprioritized: only ~12% of vanilla FNV NearReference packages resolve to
  anything spawnable (`db42dee7`).
- **M41.5 NPC idle variety** — per-actor phase/speed desync on shared idle
  clips so a room of NPCs stops animating in lockstep, plus the
  furniture-marker foundation (`004b51c7`, PR #1977). Related: accum-root
  translation now resets when a clip has no root channel, fixing actors
  drifting off their placement (`bb07f48c`).
- **Format / animation correctness** — `CycleType::Reverse` now folds
  ping-pong over a full period instead of a half (#1980); ragdoll non-body
  descendant bones are re-derived from the simulated pose (#1979); the CSG
  reader rejects a short non-final chunk instead of mis-addressing the PSG
  stream (#1986); FO4 shader-flag-only materials seed an alpha-test
  threshold (#1985).
- **Audit doc-rot + hardening bug-bash** — closed doc-rot across renderer
  and SoundCache docstrings (#1859, #1989/#1990/#1991, #1988/#1992/#1993,
  with an SVGF firefly-hoist regression test), documented every renderer FFI
  unsafe block with a SAFETY comment (#1904), pinned `SHADOW_MASK_*` to an
  8-bit ceiling at the packing site (#1913), and filed the ECS-core (clean,
  0 findings), audio-subsystem, and four renderer-dimension audit reports.
- **Cross-cutting docs** — new source-cited walkthroughs for NPC spawn / AI
  packages, save/load round-trip, and exterior-grid streaming, each landed
  alongside a fix for the ROADMAP/module drift it exposed (M42 sit-enter,
  M45 load-apply contradiction, and streaming `radius`/`app_step.rs` drift
  respectively).

Net: tests 3549 → **3587** (+38); `src/` LOC ~270 020 → ~272 700 (+~2 680);
no bench delta — bench-of-record `1c26bc25` is now 613 commits stale
(R6a-stale-15 still gates any current FPS claim). No hot-path shader/pipeline
change landed this session.

## Session 55 — "Ghostbusters": M47.2 QUST fragment keystone + VWD/ghosting root-cause + a 100-issue audit bug-bash tail  (2026-07-11, `c4d5996f..5fb2e666`, 82 commits)

Opened on the M47.2 scripting runtime and the long-open interior-ghosting
investigation, then spent the back half of the session working through five
`AUDIT_RENDERER` / `AUDIT_NIF` / `AUDIT_TECH_DEBT` reports filed 2026-07-05
through 2026-07-09, closing well over 100 individual low/medium-severity
findings two-at-a-time via the `/fix-issue` pipeline.

- **M47.2 scripting runtime** — the QUST VMAD fragment-section decoder
  (`parse_quest_fragments`, layout derived + cross-validated against all
  856 fragment-bearing `Skyrim.esm` VMADs) and its cell-loader population
  wiring landed (`8a70b81a`), so vanilla quests now advance stages from
  decompiled `.pex` fragment bodies instead of test fixtures — the
  quest-fragment lowerer/dispatcher covers 69.5% of the script corpus and
  had been built and unit-tested but dead at runtime until this session.
  Three scripting front-end hardening passes closed decline/coercion leaks
  and a lexer bug that swallowed subtraction (#1905–#1909).
- **VWD / interior-ghosting root cause** — materialised the
  long-parsed-but-unconsumed `VisibleWhenDistant` base-record flag as a
  real per-placement marker component with its spawn plumbing pinned
  (#1889/#1890/#1891); added a `DBG_VIZ_MOTION` debug view to root-cause
  the diagonal double-image ghosting artifact live, and traced it to a
  repeated camera/capsule desync on interior cell transitions rather than
  a shader bug (#1874) — closes an investigation open since Session ~53.
  The same `radius_load`/`radius_unload` streaming-hysteresis z-fighting
  bug found in the object/placement LOD rings (#1866) turned out to have
  an identical, separately-confirmed sibling in the terrain LOD hole-mask
  (#1871).
- **NIF parser hygiene** — 16/24-bpp uncompressed DDS decoding (#1542),
  `BSDismemberSkinInstance` body-part flags surfaced onto `ImportedSkin`
  (#1659), BGEM grayscale-to-palette-alpha forwarding (#1580), four raw-
  BSVER version gates restored (#1838/#1839), a live 7-game clean-rate
  sweep that refreshed two stale-low doc matrices and tightened
  Starfield's regression floors to match the FO4 precedent (#1900), plus
  a dozen smaller allocation-hygiene / named-constant fixes (#1885,
  #1902, #1898, #1903/#1896/#1901).
- **Renderer correctness + doc/comment hygiene** — one real behavioral
  fix (env-map metalness lift no longer fires on the unauthored `[1,1,1]`
  specular struct default, #1873) alongside a long tail of stale-comment
  corrections the renderer audits surfaced: dead `composite.frag`
  fog-fallback code removed post-`VOLUMETRIC_OUTPUT_CONSUMED` (#1926), a
  drifted SPIR-V version on two shaders caught and pinned with a new
  regression test (#1929), the Halton TAA jitter gate now respects
  `taa_failed` (#1932), and roughly a dozen comment-only corrections
  (memory-budget.md call-site attribution, GpuLight/GpuCamera doc drift,
  sun-direction sign convention, water/caustic/debug-pass comments).
- **Structure + ECS/save hygiene** — `main.rs` split into `boot.rs` /
  `app_step.rs` (#1858) plus two more 2000+-LOC file splits
  (`cell_loader/references.rs`, `import/collision.rs`, #1876/#1877) with
  27 audit-skill references re-pointed afterward; poisoned-lock naming
  fixes in `clear_entities`/`insert_resource` (#1836/#1837), ActorValues
  save coverage + an NPC-spawn-stamp save gap guard (#1834/#1835), and a
  ragdoll seed-time-scale snapshot bug (#1852).

Net: tests 3431 → 3549 (+118); Rust LOC (excl. `tests/`) ~263,696 →
~270,020 (+6,324); source files 650 → 668 (+18); open issue dirs 1725 →
1825 (+100, expected churn from filing + closing the audit bundle).
Bench-of-record unchanged at `1c26bc25` (2026-06-03) — now 584 commits
stale (was 501); every renderer touch this session was a doc/small-
blast-radius fix, not hot-path code, so no new drift risk was added.

---

## Session 54 — "The Invisible Man": CHARAL new mechanism families (affliction/stealth/affinity) + per-game ruleset extensions + audit bug-bash  (2026-07-04, `1b4e8e84..8ec1f0aa`, 63 commits)

Continued the CHARAL research/build cadence from Session 53: a long stretch
of UESP/Fandom wiki fetches (Skyrim, Oblivion, Starfield, FO76) fed three
brand-new gameplay-mechanism modules and several ruleset-doc extensions,
run alongside the tail of Session 53's `#17xx`/`#18xx` audit bug-bash
(BLAS/TLAS lifecycle correctness, save referential-integrity, decompiler
hardening) that carried into this session's commit range.

- **CHARAL new mechanism families** — `AfflictionTable`/`AfflictionStatus`
  pool/threshold model (`91fc25da`) for Fallout Radiation/Poison, later
  confirmed to also fit Vampirism's monotonic hours-since-feeding pool across
  both Oblivion and Skyrim (cross-game pattern, not built as a system yet);
  a stealth-detection module (`9df3c2f2`) wired into `byroredux-core`; a
  companion `Affinity` system with clamping + reaction-tier mechanics
  (`8a67d7d9`), later extended for Starfield's dual-gated (score + real
  elapsed time) variant.
- **CHARAL per-game ruleset docs** — new `charal-oblivion-ruleset.md` and
  `charal-starfield-ruleset.md` (`3d79cf7b`/`d4c13921`); FO76 ruleset doc
  (`b6a2e31e`); Skyrim doc extended with Lockpicking/Sneak Detection
  (`8b1297b4`), full Armor Rating/Damage Reduction (`ef594d9f`), Starfield
  affinity + a Papyrus-grammar-extensions note (`53e05497`), and Oblivion
  doc extended with disease/enchanting/vampirism cross-game comparisons plus
  Acrobatics jump/fall-damage formulas (`406ec6fb`/`8ec1f0aa`).
- **Two new Skyrim `DerivedStatFormula` entries** — Light Armor Rating
  multiplier, the first skill-derived entry in the Skyrim table
  (`7a42ddd8`); Carry Weight (`250 + 0.5×BaseStamina`, `c0bea64c`), which
  surfaced a real architecture gap (Carry Weight must read Stamina's *base*
  layer only, ignoring Fortify Stamina, but `DerivedInput::read()` always
  called `current()`) — resolved additively with `.a_from_base()`/
  `.b_from_base()` builder methods packed into the struct's existing spare
  padding byte, zero behavior change to any pre-existing formula, `size_of`
  still exactly 32 bytes.
- **Audit bug-bash tail (`#1717`–`#1869`)** — BLAS/TLAS lifecycle
  correctness (scratch-buffer destruction timing #1782, mid-batch eviction
  byte accounting #1792, skinned-BLAS scratch barrier AS_READ bit #1790,
  first-sight bind-inverse requeue #1791, redundant post-BUILD refit skip
  #1812); render correctness (GI light sort-by-influence #1800, FO4
  Additive/Multiplicative blend-factor fix #1823, particle color-fade
  quantization #1795, two-sided blend/z_write gating #1804); save/world
  referential integrity (load-time validation #1844, stable player-body
  form id for live load #1846, explicit form_id_column flag #1845,
  QuestStageState/QuestObjectiveState save registration #1862, batched
  QuestStageAdvanced events #1864); PEX decompiler hardening (recursion
  depth cap #1815, panic containment #1816, sentinel BSGeometry mesh-slot
  iteration #1828/#1829); a `SkinSlotPool` module split out of
  `resources.rs` (#1869, 2077 → 1210/875 LOC); two new audit-report bundles
  (Starfield compat + tech-debt, comprehensive July 3 sweep).

Net: tests 3327 → **3431** (+104); src/ LOC 258 883 → **263 696** (+4 813);
total LOC 273 687 → **278 668** (+4 981); no bench-relevant renderer
hot-path change this session — bench-of-record `1c26bc25` now **501**
commits stale (R6a-stale-15 still gating any current FPS claim).

---

## Session 53 — "Frankenstein": CHARAL character abstraction layer + audit bug-bash  (2026-07-01, `8d653b48..d6d46c27`, 61 commits)

Two threads. The feature thread stood up **CHARAL** — the Character Abstraction
Layer, the canonical attributes / skills / perks / leveling / derived-stat tier
that per-game rulesets translate into — from its design doc to a working,
per-game-assemblable implementation. Underneath ran a broad audit/tech-debt
bug-bash (~35 `#17xx` refs) carried over from the 2026-06-23 audit-suite run.

- **CHARAL foundation** — new `crates/core/src/character/` tier: design doc +
  index (`e6b5474f`), `CharacterLevel`/`Perks`/`Background` + `LevelingModel`
  (`be3e69d7`), `CharacterRuleset` + `DerivedStatFormula` with the Fallout
  builders (`b4ee7bfe`), the reputation family (Karma + FNV Fame/Infamy grid,
  `6476c15a`/`79371213`/`d354e610`), and the affliction/resistance model
  (`0f6f0771`). Substrate: production `ActorValues` + `GetActorValue` (#1663,
  `49d3745a`) and FNV/FO3 auto-calc NPC population (`fad3890b`).
- **CHARAL per-game rulesets** — `AttributeSet` canonical attribute union +
  rosters (`41222b60`); `SkillSet` + governing-attribute map (`1a54e40a`); TES
  derived pools Health/Magicka/Fatigue (`2b9147ae`); `LevelingModel` promoted to
  an enum with `SkillUse` (Oblivion) + `SkillXp` (Skyrim) variants and per-game
  builders (`33cb81ed`/`0eba1152`); leveling-efficiency procedurals —
  `oblivion_attribute_bonus` (+1…+5, `7b1d7758`), `oblivion_health_gain_per_level`
  (`5891eb70`), Skyrim skill-XP curve (`d6d46c27`); Fallout FO3/FNV skill roster
  unified as the single source the population path consumes (`283cc447`). All
  wiki/UESP-sourced (Fallout/GECK/Elder Scrolls wikis credited in README).
  Oblivion + Skyrim assemble end-to-end; Morrowind out of scope.
- **Condition functions** — GetLevel / GetXPForNextLevel / GetIsClass / GetIsRace
  (`206ad4c9`), GetReputation / GetReputationThreshold (`1a69e2be`), + `condition`
  and actor-value console commands (`e9aece79`/`34f16c3e`).
- **Audit bug-bash (#1746–#1781)** — NIFAL collision (bhkPackedNiTriStripsShape
  per-axis scale #1777, NiParticleSystem local transform #1333); Vulkan hot-path
  refactors (draw_frame/App::new/recreate_swapchain/build_core_device splits
  #1748/#1670/#1671/#1749, pipeline+descriptor helper routing #1750/#1751/#1752);
  WATR colour offsets #1778; per-REFR VMAD override scripts #1737; save-durability
  + decompiler hardening #1713/#1714/#1765/#1766; ragdoll/sky correctness
  #1770/#1771/#1772; a large stale-doc/lockstep sweep (#1754–#1760, #1773–#1776,
  #1780, #1781). Three audit reports added (NIFAL, runtime+scripting, tech-debt).

Net: tests 3201 → **3327** (+126); src/ LOC +~9 814 (249 069 → 258 883); no bench
change — bench-of-record `1c26bc25` now 437 commits stale (R6a-stale-15 gating).

---

## Session 52 — "Far and Away": Audit bug-bash: distant-object LOD, condition functions, M47.2 fragment lowerer  (2026-06-26, `70ea69e6..af359ed8`, 42 commits)

Driven by the 2026-06-23 audit-suite run (`e2f8923e` bundles the suite summary +
tech-debt reports). The session worked the findings — 53 issue refs across fixes,
triage, and stale-doc corrections — while landing three real feature threads on
top: distant-object LOD for the older games, four CTDA condition functions, and
the M47.2 fragment lowerer (b2).

- **Distant-object LOD (M35 / EXAL render side)** — implemented the
  Oblivion/FO3/FNV `DistantLOD\*.lod` → `_far.nif` placement scheme (#1726), the
  last `_far.nif` item on the M35 Remaining list; added a full-model-path fallback
  for distant meshes (`10e531ae`); render real Oblivion distant-terrain LOD
  textures and suppress the bogus synthesized LOD that masked them (#1745);
  extended default exterior full-detail render distance to radius 12 (`a525e92c`).
- **CTDA condition functions (M47.1 follow-through)** — turned four of the five
  M47.1 trace-log stubs into real evaluators: GetDistance + GetFactionRank
  (#1664/#1665), GetIsID + HasPerk (#1666/#1667); resolved CTDA Global comparands
  through a new `Globals` World resource (#1668). Triaged #1661 (stale) and
  re-scoped #1663 to the AV milestone.
- **M47.2 scripting** — fragment lowerer b2 (effect table + quest-stage dispatch,
  `9b375200`) on a new compositional guard-primitive engine that `quest_stage_gate`
  now rides (`2d4c350d`); corpus-shape survey + recognizer-scaling design
  (`1daa28dc`, `f2b07d30`); single-statement-body guard (#1719); drain
  `OnTriggerEnterEvent` + sibling markers in event cleanup (#1727). PEX/parser
  hardening: bound var-arg pre-allocation (#1710), guard statement-recursion depth
  (#1712), recursion cap + dead-code/dup cleanup (#1729/#1704/#1735/#1709/#1627),
  cell-loader + decompiler robustness (#1655/#1734/#1732, document #1711),
  control_flow doc correction (#1738).
- **Physics / ragdoll** — keyframe live NPC ragdoll bones instead of
  free-simulating (#1698 partial) + bound physics catch-up substeps to a
  wall-clock budget + awake-faller diagnostic naming the collider-gap culprits;
  surface dropped ragdoll constraints + fix trimesh bone inertia (#1539/#1540);
  stop applying `havok_scale` to `bhkNiTriStripsShape` collision geometry (#1744).
- **Save/load durability (M45)** — pre-flight a live load before tearing down the
  current cell (#1697); validate `ItemStack.instance` + FormId resolvability before
  save (#1700); document + guard the `MUTABLE_DELTA_COLUMNS` delta-safe invariant
  (#1720); exclude `AnimationPlayer`/`AnimationStack` from live load-apply deltas
  (#1696); save durability + reproducibility + clean errors (#1702/#1706/#1708/#1716).
- **Per-game ESM** — decode Starfield LIGH DAT2 light data (656 Cydonia lights,
  #1567); FO3 36-byte XCLL warn + skip deleted-REFR tombstones (#1730/#1660); apply
  the #1510 Starfield stub discriminator to `BSEffectShaderProperty` (#1721).
- **Tech-debt / audit infra** — split `asset_provider.rs` (3405 LOC) into a
  directory module (#1669); demote audit-runtime `bench_fps_*` from hard gate to
  advisory (#1701); hard-fail the M41 equip smoke below a 6-NPC floor (#1560);
  correct the feature-matrix M45 + M47.2 "unstarted" rows (#1699); persist
  animation text-event scratch via `AnimScratch` (#1725); stale-doc corrections
  (#1703/#1707/#1715/#1733/#1741, #1722 EXAL boundary, #1723 SCHR pad, #1724
  NifImportRegistry).

Net: tests 3118 → **3201** (+83); src/ LOC ~244 447 → ~249 069 (+~4 622); total
LOC ~261 644 → ~267 236 (+~5 592); 53 issue refs closed/triaged. No bench delta —
no GPU bench this session; bench-of-record `1c26bc25` now 375 commits stale
(R6a-stale-15 still gating). Audit-suite bug-bash with three feature threads; no
milestone fully closed (M35 `_far.nif` sub-item shipped).

---

## Session 51 — "The Imitation Game": M47.2 compiled-Papyrus pipeline (.pex decompiler + recognizer + triggers)  (2026-06-22, `65239fec..f1a00e89`)

ROADMAP pick after M45/M45.1: M47.2 (full scripting runtime), unblocked by M30.2
(full `.psc` parse) and M47.0/M47.1 (event hooks + condition eval). Three forks
chosen up front: a **full `.pex` decompiler** (run vanilla *compiled* bytecode,
not just `.psc` source), **scale the recognizer catalog** (not a general AST→ECS
lowering), and **Obscript via SCTX** (deferred phase). The session shipped the
vertical slice end-to-end — compiled bytecode → ECS behavior, no VM — plus the
trigger-volume dispatch.

- **`.pex` decompiler** (`crates/pex`, new crate) — a Rust port of Champollion.
  Opcode table + version-aware reader (`70d294fa`), a corpus smoke harness over
  real archives (`c9048259`), then the 5-phase pipeline: basic-block CFG
  (`299458e8`), opcode→node lifting + copy-propagation (`0953f45a`), control-flow
  reconstruction (`f67aa4c4`), lowering to the `byroredux_papyrus` AST with a
  fidelity gate against the R5 `.psc` reference (`56a2beef`), and short-circuit
  boolean reconstruction (`22010d60`). Verified: 99.996% of the entire shipping
  Papyrus corpus (26 640/26 641) decompiles to AST with zero panics; real
  `DA10MainDoorScript.pex` reproduces the R5 reference shape.
- **Scripting-translation bridge** — `translate_pex` (`c5293ef7`) decompiles
  `.pex` and runs it through the existing recognizer chain (no new `ScriptSource`
  variant — the decompiler targets the same AST `.psc` parses to). VMAD bindings
  are now retained on base records (ACTI/CONT/NPC) with a
  `base_record_script_instance` accessor (`d246f971`); the cell loader's
  REFR-attach path resolves each scripted REFR's VMAD-named `.pex` from a
  `--scripts-bsa` archive and runs the chain (`fcd46e90`, `f270fd13`).
- **Recognizer catalog scaling** — quest-advance broadened from the single DA10
  guarded shape to the whole `default*SetStage*` family (`57df98a5`): player-gated
  (`akActionRef == Game.GetPlayer()` → PlayerOnly) and unconditional, each
  declining on any unmodeled condition term. Then unified with triggers
  (`eebd07b5`): one `quest_advance_system` consumes both `ActivateEvent` and
  `OnTriggerEnterEvent`; one recognizer matches `OnActivate` or `OnTriggerEnter`.
- **Trigger-volume dispatch** — the runtime emit site: a `TriggerVolume` component
  + edge-triggered `trigger_detection_system` (`1712959b`), and a cell-loader
  branch that builds world-space volumes from `XPRM` box/sphere primitives on
  invisible (MODL-less) scripted trigger REFRs (`c8c8e5e9`). XPRM extents read as
  half-extents per the verified CK / `bhkBoxShape` / `XMBO` convention. A per-cell
  `M47.2 scripts:` summary + the `m47-triggers.sh` smoke test gate the engine path
  on real data (`f1a00e89`); a coverage pass swept every reachable seam
  (`92560525`).
- **M45.1 tail** — player pose restoration for live loads (`93b06b95`, PR #1695),
  closing Session 50's live-load theme; landed after that session's HISTORY append.

Net: tests 2985 → 3118 (+133); src/ LOC 235 913 → 244 447 (+8 534); new crate
`crates/pex`. M47.2 in progress — the `.pex` / quest-advance / trigger slice ships;
recognizer catalog still small (OnEquip/OnHit need emit sites), 136-event dispatch
and perk entry-point composition remain.

---

## Session 50 — "Edge of Tomorrow": M45 + M45.1 Save/Load (library + live load)  (2026-06-21, `bd2d0de2` + `48e18c4f`)

ROADMAP pick: M45 was the only unblocked top-tier (Tier 1–4) capability
milestone — M40 (world streaming) closed in Session 40, and M45 is pure-Rust
ECS-data work with no GPU/game-data dependency, so it was workable end-to-end
from the keyboard. Built the full save/load **architecture** (the design from
the long-standing SaveGame-invariants note) as a new `crates/save`.

- **Snapshot core** — `SaveRegistry`: type-erased per-component/-resource
  save/load closures the binary populates with the curated game-state set
  (Transform, Name, Parent/Children, Inventory, EquipmentSlots, Light*,
  Animation{Player,Stack}, ScriptTimer, FormIdComponent, ItemInstancePool).
  Versioned binary container (magic / major+minor / FNV schema-fingerprint /
  CRC32 / payload-len header + serde_json payload); `decode` refuses bad
  magic, major-version skew, schema drift, truncation, and CRC corruption
  before any parse.
- **Drivers + entity-id preservation** — `save_world(&World)` /
  `restore_world(&mut World)`. The load de-risk: there's no `spawn_at`, but
  `insert`/`insert_batch` only require `id < next_entity`, so load sets
  `next_entity` to the saved value and re-inserts at the original (sparse)
  ids — `Parent`/`Children`/`root_entity`/handle refs stay valid with zero
  remap. New `World::clear_entities` + `set_next_entity` + `DynStorage::clear_erased`.
- **Pool round-trips** — `StringPool::dump`/`from_dump` (symbol-order
  re-intern reproduces every `FixedString` symbol) + a `fixed_string_serde`
  adapter so `Name` serialises its raw symbol; `FormIdComponent` persists the
  **stable `FormIdPair`** (resolved through `FormIdPool`), never the
  session-local handle, honouring the type's "never stored in saves" contract.
- **Durability + validation** — crash-safe atomic write
  (`tmp → fsync → read-back verify → rename`) + round-robin `SaveRing` so a
  quicksave never clobbers the last good save; `validate_world` pre-save pass
  (Parent⇄Children, equip indices, clip-handle resolution, dangling refs)
  refuses to persist a structurally broken world.
- **Binary wiring** — `build_save_registry` + `SaveState` resource; `save [slot]`
  (validate + snapshot + atomic write) and `save.info <slot>` (decode + verify
  + summarise) console commands. New core `save = ["inspect"]` feature; serde
  derives on Name / Parent / Children / FormIdPair / PluginId (Value-safe hex
  string for the u128) / LocalFormId / ItemInstance{,Pool}; scripting `save`
  feature for ScriptTimer.
- **M45.1 live load-apply** (`48e18c4f`, branch `feat/m45.1-live-load`) — the
  **change-form model**: `load <slot>` reloads the saved cell through the
  existing loader (full GPU/physics/camera setup), then overlays saved
  game-state deltas keyed by stable `FormIdPair`. Because reloaded entities
  get fresh ids, deltas can't restore by entity id — `build_form_id_remap`
  composes saved-entity→pair (snapshot form-id column) with pair→live-entity
  (reloaded world) into an `old→live` map, and `apply_deltas` overlays only a
  curated *mutable* column set (Transform / Inventory / EquipmentSlots /
  Light* / Animation* / ScriptTimer); structural/identity columns
  (Name / Parent / Children / form-id key) are not replayed. New
  `CurrentCellContext` resource (cell + plugins) set at every interior load
  makes a save self-describing; `restore_resources` replaces `ItemInstancePool`
  wholesale first. Wired as a `load` console command + `PendingSaveLoadSlot` +
  `step_save_loads` between-frames drain. **Open refinement**: precise
  player/camera-pose restore (load lands at cell default for now).

Net: +1 crate (`crates/save`), +22 tests (17 save-crate + 2 World + 3 binary,
incl. cross-crate ScriptTimer round-trip + FormId delta-reroute), workspace +
clippy green. M45 + M45.1 both land: save, verify, and a working in-game load.

## Session 49 — "Eternal Sunshine of the Spotless Mind": RT denoiser overhaul + FO4 import-consumer arc + audit bug-bash  (2026-06-19, bac64c45..b1f86290, 79 commits)

Three threads. The headline was an **RT denoiser overhaul** (#1662) pushing
interior lighting toward reference-grade — the first material/noise-quality
landing since Session 47's Cornell arc. In parallel, an **FO4 import-consumer
arc** finally made precombined-geometry cells (MedTek / Institute) render
correctly — resolving precombines by their owning plugin, consuming the
BSConnectPoint attach graph and the model-space-normal / alpha-test shader
flags, and clearing a string of precombine material regressions. The remaining
bulk was a continued **GitHub-issue bug-bash** (#1317–#1658) across the NIF
collision / Havok parsers, ESM decoders, renderer, LOD, and tech-debt.

- **RT denoiser overhaul** (`6b061120`, #1662) — multi-scatter energy compensation (Fdez-Agüera 2019 / Filament) on the Cook-Torrance specular lobe so rough conductors stop darkening; the long-missing **SVGF à-trous spatial wavelet pass** (Schied 2017 §4.3) consuming the always-produced moments buffer the temporal-only denoiser never read — **closes M37**; **ReSTIR-DI temporal reservoir reuse** for direct soft shadows (per-pixel SSBO, scene set bindings 16/17, ping-pong, `vulkan::restir`, 4 shadow rays/frame) — **advances M37.3 to Phase 2**; PCG-hash sampling replacing the crawling IGN dither across GI / shadow / WRS / caustic; progressive 1/N caustic + shadow EMA on a parked camera. All behind `DBG_*` toggles. Supporting: #1657 GLSL/Rust `GpuMaterial` field-order pin, #1645/#1646/#1648 reservoir-removal lag reconcile, #1636 GPU-timer `host_query_reset` gate, `218b425b` interim G-buffer reservoir-attachment removal.
- **FO4 import consumers + precombines** (PR #1682/#1683) — #1590 resolve precombines by the cell's owning plugin (DLC); #1594 materialize the BSConnectPoint attach graph onto spawned entities; #1592 consume model-space-normals + alpha-test shader flags; #1585/#1586 cache `Geometry.csg` + cap steady-state cell-spawn drain; BGSM material flags on shared-precombine meshes (`efd3c41b` wall transparent/reflective regression, `022cac83` decal opaque-black); `2aac5351` DXT1 1-bit punch-through alpha in BC1_RGBA; #1651 BGSM/BGEM blend-factor GL→Gamebryo enum; #1621 InstituteBioScience runtime baseline regen.
- **NIF parser — collision / Havok / Starfield** — #1334 dispatch `bhkPlaneShape` (+ matching `resolve_shape` arm); #1604 `bhkBallSocketConstraintChain` as `bhkSerializable`; #1652 `bhk` motion_type via the full canonical Havok enum; #1609 size-skip undecoded malleable inner CInfo on FO3+ (Oblivion parity); #1606 Starfield `BSLightingShaderProperty` undocumented tail; #1531/#1534 ragdoll body/joint sweep-on-unload + finite guards; #1532/#1533 mesh-index / precombine-triangle-index hardening; #1620 reject control-byte mesh paths; #1535 non-finite glossiness drop; #1500/#1617/#1335/#1511 contract / coord-SoT / dispatcher hygiene.
- **ESM / cell loader / equip** — #1650 Oblivion 16-byte ACBS (level + gender); #1538 parse SCOL for FNV/FO3 (not just FO4+); #1546 merge cell overrides per-REFR by FormID; `234c6f1a` FO4/FO76 XCLL size reclassification (Creation-Engine, not FNV-era); #1658 prebaked-equip path walks TPLT inventory inheritance + #1656 ExtraTextureMaps unload-walk coverage.
- **Renderer + LOD bug-bash** — #1649 additive-particle instance-batching + blend-enum; #1641/#1642 soft-particle depth fade in render-origin-relative space; #1582 caustic Gaussian splat kernel hoist out of the per-light loop; #1561 `water.frag` RT-gate early-outs + pipeline/draw RT-gate; #1628/#1626 GI bounce albedo texel-mean + true hit-triangle normal; #1591 conductor diffuse-tint chromaticity; #1581 indirect-merge key two_sided+depth; #1603 cancelled-screenshot generation discard; #1647 scheduler per-system timing gate; #1644 SAFETY comments on 124 renderer unsafe blocks; #1427/#1404/#1445 teardown / format-guarantee / finite-sweep; #1536/#1537 LOD ring + texture-refcount reclaim on unload.
- **Tech-debt / infra / audit** — TD9-NEW-03 `commands.rs` per-domain split; #1619 serialize audit-runtime + document per-game debug port; Skyrim SE + Starfield compatibility audit reports; #1317 dead `class_by_type_id` map removal; #1325/#1622/#1625/#1499/#1505/#1643 stale audit / doc-comment refreshes; #1634–#1640 REG hardening invariant naming; #1593 FO4 parse-rate refresh.

Net: tests 2915 → 2985 (+70); non-test Rust LOC ~231.1k → ~235.9k (+~4.8k); total ~244.7k → ~249.8k (+~5.0k); **M37 closed** (SVGF à-trous spatial), **M37.3 → Phase 2** (ReSTIR-DI temporal direct shadows). Bench-of-record `1c26bc25` now **281 commits stale** after heavy RT-denoiser hot-path churn — R6a-stale-15 GPU re-bench still gates any current FPS claim.

---

## Session 48 — "Weekend at Bernie's": Havok ragdoll (M41.x + PHYSAL) + 56-issue audit bug-bash  (2026-06-15, 05e9ebd5..ca575eec, 53 commits)

Two distinct bodies of work that were never separately closed out. First, the
**M41.x Havok ragdoll** deliverable landed end-to-end — `bhkRagdoll` /
`LimitedHinge` / `Malleable` constraint decode through to Rapier multibodies
and writeback — then generalized into **PHYSAL**, the double-ended physics
abstraction layer spanning Oblivion/FO3/FNV/Skyrim. Second, and the bulk by
commit count, a focused **GitHub-issue bug-bash** cleared **56 of the 100**
most-recent open issues (#1541–#1640) across the NIF parser, ESM decoders,
renderer, audio, and ECS scheduler — verified against on-disk game data
(Oblivion/FO3/FNV/Skyrim/Starfield/FO76) and pinned with regression tests.

- **Havok ragdoll — M41.x + PHYSAL** (`ca631e09`..`0a0bc3ce`, PR #1528/#1529) — Phases 1–5: decode ragdoll constraint CInfo → thread the Havok graph into `ImportedScene` → build Bethesda ragdolls as Rapier multibodies → `ragdoll <id>` activation + writeback → tuning knob + smoke test. PHYSAL generalizes the per-game constraint-CInfo seam across Oblivion/FO3/FNV/Skyrim (FO4+ blocked on `BhkSystemBinary`).
- **Audit infrastructure** (`6d1e0d41`, `19e99778`, PR #1530) — deep-rewrite of all audit skills to match current code; Tech-Debt audit report (2026-06-14) + material-abstraction doc update.
- **Bug-bash — NIF parser** — #1543/#1544/#1607 old-Gamebryo `NiInterpController` base, #1548/#1550 Oblivion 24-byte CTDA, #1547 SSE OOB panic→fail-soft, #1549 skin-partition de-strip, #1559 `has_tangents` gate, #1552 FO4 `env_map_scale` gate, #1608/#1630 bsver const gates, #1589 bulk POD reads, #1610 tint/inner-layer forward, #1605 constraint-stub doc. Verified live: **Oblivion clean-parse 99.90% → 99.93%** (6 NetImmerse markers remain, #1611).
- **Bug-bash — ESM / plugin** — #1629 Skyrim RACE DATA guard, #1631 CNTO wire-size const, #1579 SF XCLL `>= 108`, #1577 placeholder-cube doc; the Oblivion CTDA fix recovers ~60k previously-dropped conditions.
- **Bug-bash — renderer / audio** — #1575 caustic u32-wrap, #1587 flush-written-range, #1588 `snap_render_origin` dedup, #1595/#1596 DXGI 88 (B8G8R8X8), #1612 audio attenuation clamp, plus ~15 stale-doc / size-comment fixes (#1562–#1566, #1572/#1574, #1599, #1613–#1615, #1618/#1624/#1627).
- **Bug-bash — ECS scheduler / ragdoll** — #1601 writeback→exclusive, #1602 stronger build-time conflict guard, #1616 invert ragdoll body-local offset.
- **Bug-bash — regression tests + baselines** — #1573/#1597/#1564/#1600/#1558 new guard tests; #1551/#1611 regenerated Oblivion per-block + truncation baselines; #1570/#1632/#1633 dead-code removal.

Net: tests 2870 → 2915 (+45); total Rust LOC ~241.8k → ~244.7k (+~2.9k); 56 GitHub issues closed (#1541–#1640); Oblivion NIF clean-parse 99.90% → 99.93%. Bench-of-record `1c26bc25` now 201 commits stale (R6a-stale-15 gate open).

---

## Session 47 — "Alice in Wonderland": RT glass/Cornell arc + camera-relative precision + Oblivion v10.x NIF + audit bug-bash  (2026-06-14, aed64034..4d61e802, 140 commits)

The longest run between closeouts so far — 11 days, 140 commits across five
threads. The driver was renderer correctness: the new Cornell-box harness
exposed glass / GI / caustic artifacts the per-game cells had hidden, and a
large-world f32 precision bug forced a camera-relative render-origin cascade.
In parallel, the Oblivion v10.x NIF truncation family kept resurfacing, the
NIFAL / renderer / ECS / safety audits produced a long bug-bash tail, and ESM
typed-schema Phase C + DIAL conversation-tree decoding advanced M24.2.

- **RT rendering correctness — Cornell-box arc** (`7b8c0752`..`afaa2fe4`, `08ed03be`) — new `--cornell` RT test scene + live `mat.*` console commands; true one-bounce GI + progressive 1/N accumulation on a parked camera; real refractive/reflective glass (IOR path, two-surface refract-on-exit); deterministic rough-metal reflection; SVGF spatial firefly rejection (Issue A), energy-preserving caustic splat + temporal-EMA (Issues B/C, grazing moiré root-caused to normal sampling); FO4 BGSM metalness from spec chromaticity not luminance (#1476). Plus shader polish: matte-default roughness, larger-reach env reflection, NormalMapHandle alpha, decal/opaque-glass handling, SSAO params, near-hard shadow disk, TAA per-pixel-motion luma-clamp gate (#1497).
- **Large-world precision — camera-relative render origin** (`bccf06f0`..`8d191d7d`, #1495/#1496/#1498) — render-origin cascade to kill f32 absolute-space jitter; rebasing across the skinned vertex path, caustic re-projection, composite `screen_to_world_dir`, `prev_view_proj` snaps, identity TLAS for skinned instances, render-origin-relative `fragWorldPos`; RT absolute-space precision ceiling documented + guarded at cell load.
- **NIF parser — Oblivion v10.x + Starfield** (`e1c06a8d`, `91e90560`, `d75035f7`, #1509/#1510) — v10.1.0.x NiInterpController + NiQuatTransform; v10.x NiPSysData + emitter trailing fields; NiBlendInterpolator bands + ControlledBlock blend fields; NiGeomMorpherController bsver=9 over-read (#1509); Starfield BSLightingShaderProperty over-read (#1510, 1036 NiUnknown → 0). Plus KeyType::Constant stepped hold (#1441), NiKeyframeController alias (#1442), NiPSysPartSpawnModifier byte-exact parser (#1444), NiPSysGrowFadeModifier finite-positive filter (#1434), particle-spawn NaN guard (#1382).
- **Audit-bundle bug-bash — renderer / NIFAL / ECS / safety** (renderer audit `e48d42dc`, safety `cdbb8d49`, NIFAL `11c9fd16`) — AllocatorResource-before-context teardown (#1483), hostQueryReset decoupled from ray-query, egui render-pass balance + explicit EXTERNAL dep (#1433), volumetrics UBO size pin, DBG_* bit value-pin, SVGF firefly clamp hoist; NIFAL fill-rate floor recalibration (#1512), shared particle-overlay helper (#1513), bitangent sign (#1516); inverted caustic sun-direction sign (#1459), water reservoir attachment count, collision-shape finite/depth guards (#1409/#1385), Rapier body/collider release on unload (#1520), `animate_lights` per-frame alloc drop (#1380).
- **ESM semantic decode — M24.2 Phase C + DIAL** (`c82bea9c`, `a233d8e9`, `01cfa3d0`, `6873438c`) — DIAL PNAM-chain + TCLT-edge conversation tree with FormID remap through DIAL/INFO/AVIF; typed `read_sub::<T>` schema-layer Phase C prototype (ENCH ENIT, SPEL SPIT, MGEF DATA) — the R2 typed-decoder bet gets its first compile-time-layout consumers.
- **Infra / hygiene** (`c2cbc6ac`, `32ec26bf`, `aee566ce`, `7301f5c2`) — `[defaults]` launch table in profiles.toml (default game/cell/paths); workspace clippy clean under `-D warnings`; R6a-stale-15 canonical bench harness scaffold; CI alsa-sys dep; headless-safe footstep/timeout tests; per-game fill-rate floors + golden baseline refresh (#1320); BSVER/BGSM canonical-name migration (#1336/#1357); DoF degenerate focus_dist guard + GpuCamera doc (#1525/#1526).

Net: +97 tests (2773 → 2870), +~6 650 non-test LOC (~221 700 → ~228 350; total ~234 300 → ~241 846). Bench-of-record unchanged at `1c26bc25` (R6a-stale-14, 2026-06-03) and now **146 commits stale** with heavy RT hot-path churn — R6a-stale-15 GPU re-bench gates any current FPS claim.

---

## Session 46 — "Unbreakable": R6a-stale-14 + renderer stability + M24.2 Phase 2 + ReSTIR-DI Phase 1  (2026-06-03, 017996bc..04b8d4d9, 30 commits)

Session 46 opened on the heels of Session 45's CSG precombined geometry + NIFAL surface-audit dual landing, which left three build-breaking crates (sfmaterial, scripting, renderer) and a pending R6a-stale-14 bench cycle. The first half of the session burned through the stability and material backlog; the second half pushed two new capability threads: M24.2 Phase 2 semantic ESM decoding and a ReSTIR-DI Phase 1 reservoir landing.

- **Renderer stability (7 commits)** — BUILD-SFMATERIAL/SCRIPTING/RENDERER-TEST/NIF-type-mismatch all resolved (`a7083568`); REND-#1447 (SPIR-V recompile after DoF CameraUBO) and #1448 (screenshot extent captured at record time, not resize time) closed (`e6df0f5b`/`f8e5daad`); TLAS resize defensive `queue_wait_idle` + scheduler undeclared-parallel guard (#1390, #1394) landed (`a7e1502b`); compile-time 24-bit TLAS guard + color-curve sentinel filter (#1392, #1393) (`c7ef15ca`); AllocatorResource drop-before-renderer-destroy ordering (#1406) (`299e6a84`); BGEM failed-paths flush-on-overflow replaced with half-eviction (#1430) (`797424e4`).

- **Performance wins (3 commits, 6 issues, #1371–#1379)** — per-frame dirty-Vec + animation-entity collect allocs eliminated (#1371, #1372) (`22b5f558`); billboard gated on camera motion + visibility snapshot + ordering pin (#1374–#1376) (`b3ce77f2`); GT gate hoisted + LOD cap assertion + bone pool contracted after sweep (#1377–#1379) (`ea412594`). Combined effect: Whiterun control bench +10.0% FPS (329.8 → 362.8) confirmed at R6a-stale-14.

- **BLAS/RT correctness + bench (2 commits)** — IsCollisionOnly synthesized-collider gate (`1c26bc25`): FO4/Starfield synthesized trimesh colliders no longer enter BLAS (ghost-entity approach mirrors the bhk authored-collision path); R6a-stale-14 bench confirmed at HEAD `1c26bc25` (Prospector +6.7% FPS / fence −4.6%, Whiterun +10.0%, MedTek baseline now 65.2 FPS / 21 414 ent from M49 CSG load) (`17073409`). R6a-stale-15 filed for full fence-recovery confirmation.

- **ReSTIR-DI Phase 1 (1 commit)** — Reservoir structs + initial candidate-sampling path wired into `triangle.frag` + `VulkanContext`; `RESERVOIR_FORMAT = R32G32B32A32_UINT` + `reservoir_view` added to GBuffer (`9abbe510`). Temporal accumulation + spatial resampling passes remain Phase 2.

- **Material improvements (5 commits)** — BGEM base_color/base_color_scale forwarded as effect emissive (#1358) (`a2a36d2d`); BGEM fresnel_power + grayscale_to_palette_scale + grayscale_texture forwarded (#1453–#1455) (`87ec0268`); BSEffectShaderProperty.lighting_influence packed into GpuMaterial bits 16–23 via `pack_effect_shader_flags`, EFFECT_LIT branch wired + auto-gen constant propagated (#890, EFFECT-LIT closed) (`ea044b68`); FO3/FNV PBR classification overhaul + light direction zup_point_to_yup fix (`83d6a155`/`b4c453c7`).

- **M24.2 Phase 2 ESM semantic decoding (1 commit)** — QUST per-stage CTDA, SPEL/ENCH EFID/EFIT chain, MGEF full effect struct + flags, AVIF PERK list lookup, and INFO records all semantically decoded (`45509f4f`). DIAL full conversation tree and per-function-type EPFD depth remain open; Phase C (typed `read_sub::<T>` schema layer) deferred.

- **Physics extension (1 commit)** — Autostep on stairs and doorsteps + smooth camera step-up attached to the M28.5 kinematic character controller (`99af1f79`); closes the most friction-prone navigation edge case in vanilla Bethesda interiors.

- **Infrastructure (2 commits)** — Tech-debt audit command scaffolded with detailed dimensions and sub-processes (`04b8d4d9`); comprehensive docs for plugin loading, shader pipeline, and feature matrix added (`78540d8e`).

Net: +15 tests (2758 → 2773), +1 304 non-test LOC (~220 400 → ~221 700). Bench-of-record at `1c26bc25` (R6a-stale-14, 2026-06-03): Prospector 76.2 FPS / fence=11.12 ms / 3516 ent (+6.7%); Whiterun 362.8 FPS / fence=0.98 ms (+10.0%); MedTek 65.2 FPS / 21 414 ent (new baseline, M49 CSG). R6a-stale-15 pending for fence recovery confirmation.

---

## Session 45 — "The Prestige": M49 FO4 precombined geometry + NIFAL surface audit complete + EXAL introduced  (2026-06-02, c1951b89..633729f0, 10 commits)

Three parallel arcs closed in a compact 10-commit session. The headline
was M49: FO4 precombined geometry had been deferred since Session 44 as
"blocked on `.csg` spec," but the format was cracked from first principles
and the full pipeline shipped in five commits. In the same push,
`NiRangeLODData` — the last unhandled block type from the NIFAL surface
audit — landed, closing that coverage pass. A fresh renderer audit
(`AUDIT_RENDERER_2026-06-02`) confirmed the renderer is structurally sound
and surfaced four low-stakes items.

- **M49 — FO4 Precombined Geometry closed** (`b93ad7a9..2900de70`):
  `BSPackedGeomObject` TLV format cracked without external spec. Pipeline in
  five commits: `crates/bsa` gains a `.csg` reader; NIF import decodes CSG
  geometry to Y-up meshes; cell-loader spawns precombined entities; LOD
  selection fixed to one tier per object (was spawning all three); texturing
  wired through the owning REFR's shape slot indices. Closes M49 (#1351 /
  #1188 Stage A). Sub-items remaining: `_precomb.nif` collision, `.uvd`
  occlusion volumes.

- **NIFAL surface audit complete** (`633729f0`): `NiRangeLODData` parsed;
  `lod_group` field surfaced on `ImportedNode`. Last unhandled block type
  from the NIFAL surface sweep — surface coverage is now complete across
  the Oblivion→Starfield block set.

- **EXAL architecture introduced** (`00e38caa`): Runtime telemetry audit for
  FNV and FO4 cells. Introduces the EXAL (Exterior Abstraction Layer) design
  at [`docs/engine/exal.md`](docs/engine/exal.md) — the NIFAL-mirror for
  outdoors (terrain / sky / sun / weather / water / LOD). Distant object LOD
  identified as the primary gap.

- **Renderer audit** (`00e38caa`): `AUDIT_RENDERER_2026-06-02.md` filed 4
  new issues: #1447 HIGH (committed SPIR-V stale vs GLSL after DoF commit),
  #1448 LOW (screenshot readback stale extent on same-frame resize), #1449
  LOW (BLAS evict immediate-destroy unsafe during multi-batch cell load),
  #1450 LOW (submersion state has no hysteresis — design observation).

- **ECS lock-order CI** (`641509f0`): ABBA detector (#313) enabled in CI;
  two real lock-order cycles found and fixed (#1410).

- **Animation + NIF correctness** (`cd6bd1bb`, `00bfc203`): Inline transform
  controllers in embedded `.kf` paths now import correctly (#1440);
  `NiPSysEmitter` spawn scalars guarded against non-finite/non-positive
  (#1411).

Net: tests **2735 → 2752** (+17), src LOC **~218 000 → ~220 400** (+~2 400),
10 commits. Bench-of-record `4e2ebe8c` (2026-05-28) now **117 commits stale**;
this session touched no renderer hot paths — R6a-stale-14 carries forward.

---

## Session 44 — "Focus": audit bug-bash (FNV + Safety + FO4/NIFAL) + perf arc + stochastic depth of field  (2026-05-30 → 2026-06-01, 04cd20a1..49ec0e33, 63 commits)

The largest session since the milestone-heavy stretch: two fresh audits
(`AUDIT_FNV_2026-05-30`, `AUDIT_SAFETY_2026-06-01`) plus standing FO4 / NIFAL
findings drove a ~45-issue bug-bash, interleaved with a deliberate performance
arc and the first new renderer feature in several sessions. Unlike Session 43
(parser/ESM only), this one *did* touch the renderer + ECS hot path, so the
bench-of-record is now genuinely stale and flagged for re-run.

- **FNV cell-loader correctness & texture-refcount leaks** — refcount drops on
  cell unload for water-plane normal maps (#1338), GreyscaleLUT (#1340), splat
  layers (#1343); interior-cell lighting on runtime loads (#1340 / #1339); prior
  worldspace-sky texture release on re-acquire (#1339); ESM `XXXX` extended-size
  sub-record override (#1347); FNV WEAP `DNAM` Min Spread read as f32 (#1342);
  inline `BSPSysSimpleColorModifier` particle colors (#1345).

- **FO4 / NIFAL translation** — FO4 BGSM routed through the Disney diffuse lobe
  (#1352) + grayscale-to-palette LUT forwarded & rendered (#1353); SkinTint /
  HairTint slots no longer mis-bound as env_map (#1350); NIFAL classify-at-import
  / clamp-at-translate architecture clarified (#1346) and doc-rot cleared
  (#1365 / #1366); collision `BhkConvexSweepShape` + `BhkMeshShape` resolved
  (#1360 / #1361); FO76 + Starfield added to the translation-completeness harness
  (#1362); phantom-shape + emitter-rate FLT_MAX gates (#1363 / #1364). **M49 filed**
  — FO4 PreCombined Geometry CSG reader (#1351), blocked on a `.csg` byte-layout
  spec (no-guessing policy).

- **Renderer safety & RT correctness (AUDIT_SAFETY)** — require `synchronization2`
  to fix VUID-…-4957 (#1437); destroy volumetrics pipeline on `initialize_layouts`
  failure (#1389); clamp `GLASS_IOR > 0` to prevent Inf ETA (#1395); `MATERIAL_KIND_*`
  lockstep framework (#1401); SAFETY comments + `debug_assert` in `upload_lights`,
  `gpu_timers`, `blas_skinned` (#1425 / #1432); water reflection/refraction `N*0.05`
  origin bias (VKC-007, `1c0cb585`) and caustic shadow-ray tMin 0.001→0.05
  (`13b779f5`); **water caustic floor-ray biased into the medium (`-N`) + tMin 0.05
  (#1388)**; **AS scratch-offset alignment enforced by round-up-at-use across all
  five build/refit sites (#1386)**; material-overflow debug asserts (`82dc02c7` /
  `8446c525`); volumetrics TLAS latch reset per frame (`6e851403`); dead
  `engine_info` FFI export removed + TLAS shrink-guard hardened (`7f4166ff`).

- **Performance arc** — ECS change-detection + incremental world-bound / transform
  propagation (`ad012f9d`, `99166c84`); query storage-downcast cache (`c6e983de`);
  FxHash for material/instance hot-path keys (`ac8d257a`); distant-terrain LOD
  ring streamed with the player for ~10× exterior view distance (`ce4a0cf8`,
  `bdd6563b`, `601e2969`); simulation-step sleep for static scenes (`6e55b492`);
  exterior LAND textures tiled 12× per cell (`a25f1da5`).

- **Features & infra** — stochastic **depth of field** via TAA-accumulated aperture-
  disk jitter (`400fa68f`, opt-in, zero-cost at `aperture==0`); `BYRO_HOUR` env
  override for deterministic time-of-day renders (`40008a79`); GitHub Actions CI
  with headless Vulkan-validation bench (`22a1af5e`); `BYRO_PROFILE` per-phase
  `build_render_data` breakdown (`9bff2b47`); missing NIF/SPT logging when not
  found in BSA (`49ec0e33`).

Net: tests ~2683 → **2735** (+52), src LOC ~214 350 → **~218 000** (+~3 660),
63 commits. Bench-of-record `4e2ebe8c` (2026-05-28) now **106 commits stale** and —
unlike Session 43 — this session touched the renderer/ECS hot path (FxHash keys,
incremental propagation, terrain LOD); a re-run is warranted (DOF itself is
opt-in/zero-cost). No bench re-run this session — flagged in ROADMAP Known Issues
as R6a-stale-14.

## Session 43 — "Back to the Future": audit-bundle bug-bash: v10.0.1.0 "old Oblivion" NIF + Oblivion/Starfield ESM-XCLL + tech-debt sweep + M47.2 VMAD  (2026-05-28 → 2026-05-30, 86d32e5f..b2e04548, 38 commits)

A pure audit-driven closeout session, no milestone churn. Three fresh 2026-05-28 audits
(AUDIT_OBLIVION, AUDIT_TECH_DEBT 11-dim sweep, plus a NIF adversarial-probe report) plus the
standing renderer/skinning findings fed a ~30-issue bug-bash. The marquee arc was bringing the
rare **v10.0.1.0 "old Oblivion" NIF format** from "truncates at the first undispatched block" to
"all 64 vanilla v10.0.x files in Oblivion - Meshes.bsa parse clean." The version-specific layout
deltas were routed through named `NifVersion` helpers (per the GameVariant doctrine) rather than
scattered raw `version < N` checks. M47.2 (Papyrus→ECS scripting) advanced with VMAD decode.

- **v10.0.1.0 "old Oblivion" NIF format support (#1329, #1337, #1310/#1301, #1302)** — #1329 fixed
  the Havok collision chain: `bhkConvexSweepShape` + `bhkMeshShape` parsers, the root-cause
  groupID over-consumption (the `bhkRefObject` subtree skips the v10.0.x NiObject groupID; the
  `*CollisionObject` family keeps it), `bhkMoppBvTreeShape` `Offset` version-gate, and a dedicated
  `bhkRigidBody` v10.0.x CInfo path. #1337 finished the chain (`bhkNiTriStripsShape.Scale` gate,
  `NiSkinData` inline partition ref, `NiSkinPartition.Has Bone Indices` read unconditionally,
  dedicated `BSKeyframeController` parser) → 64/64 v10.0.x files clean. #1310/#1301 + #1302 fixed
  the v10.0.1.x phantom-bool / phantom-weight reads on `NiTriStripsData`/`NiTriShapeData`/
  `NiGeomMorpherController`. New named version helpers: `has_object_group_id`, `has_mopp_offset`,
  `has_havok_strips_scale`, `has_skin_data_partition_ref`, `has_keyframe_controller_data`,
  `uses_old_rigid_body_layout`. All gates `version < 10.1.0.0` → zero impact on any other title.

- **Oblivion ESM / cell-lighting audit (OBL-D3/D6)** — #1312 split the XCLL extended-field gate
  per-field (`dir_fade`@≥32 / `fog_clip`@≥36 / `fog_power`@≥40) so the full 36-byte TES4 XCLL keeps
  both authored fields — 0 → 1770 lit cells recovered on real Oblivion.esm. #1304/#1311 corrected
  INFO TRDT byte 0 (it's `EmotionType`, not a response number; added `response_number`@12). #1307
  DIAL `DATA` dialogue-type byte; #1308 quieted the index-01 FormID-remap warn spam (Bethesda
  authoring artifact, passed through, not clamped); #1303 derived Oblivion `<base>_n.dds` normal
  maps; #1305 + #1328 wired Oblivion worldspace ocean water (XCLW `#INT_MIN#` sentinel + WRLD
  DNAM default height); #1306 recovered FX emitters dropped on a `NiPSysRotationModifier`
  under-read; #1326 fixed the `NiPSysGravityModifier` World-Aligned gate; #1327 deleted dead
  `NiPSysBlock` legacy arms.

- **Starfield XCLL + roadmap (#1293, #1290)** — #1293 proved (xEdit SF1 + 11,985 real cells) that
  Starfield's 108-byte XCLL is NOT "Skyrim + 16-byte tail": it shares only bytes 0-39 then diverges
  into a volumetric height-fog model (no ambient cube). Added a dedicated `game == Starfield`
  decode path + `StarfieldLighting` struct — the old Skyrim arm had been misdecoding ~52 bytes of
  every SF cell. #1290 refreshed the SF forward-blocker chain (post #762/#1289).

- **Renderer / GPU-struct tech-debt** — #1285 routed `MAT_FLAG_*` bits 5-9 through the generated
  shader-constants header (was hand-written `#define`s, no lockstep test); #1287 corrected the
  GpuMaterial-is-260B spec-rot (actual 300B) in the audit skill + shader doc; #1321 refreshed
  stale GPU-struct sizes + deleted-`classify_pbr` doc refs; #1309/#1315 fixed the `resolve_pbr`
  doc link + the false "wireframe unimplemented" comment (it's fully wired); #1297/#1298 added a
  skin-slot capacity-reconcile guard against an OOB compute write on mesh remap (symmetric with
  the BLAS `validate_refit_counts`); #1299/#1300 fixed skinned-BLAS doc rot + a scratch-serialize
  barrier before the first skinned build; #1296 relabeled `overflow_attempt_count` as per-call.

- **Tech-debt sweep (AUDIT_TECH_DEBT_2026-05-28, 11-dim)** — #1318 deduped `read_zstring` + routed
  the flip through the canonical helper; #1319 named the `bsver` thresholds + pinned the
  `skin_vertices` workgroup; #1320 added assertions to `dump_prospector` (partial); #1322 demoted
  the legacy FormId bridge to `pub(crate)`.

- **M47.2 — Papyrus→ECS scripting (VMAD decode)** — canonical scripting-translation layer +
  rumble / quest-gate recognizers; structured `ScriptInstanceData` VMAD decode (Skyrim+ script
  instances); Phase 5a decodes VMAD script instances onto base records.

- **Audit infrastructure** — added AUDIT_OBLIVION_2026-05-28 + AUDIT_TECH_DEBT_2026-05-28 +
  a NIF adversarial-probe report; brought audit infra current + added the `audit-nifal` skill;
  attributed the Disney-BSDF lobe (GLSL-PathTracer MIT + Burley 2012); reconciled the load-bearing
  renderer/NIF architecture docs.

Net: tests ~2635 → 2683 (+48); LOC total ~222,983 → 226,751 (+3,768); source files 549 → 559
(528 non-test); workspace members 21 (flat); open issue dirs 1183 → 1224. No bench delta —
the session touched parser/ESM/audit/scripting + one skinning safety-guard, not the renderer
hot path; bench-of-record `4e2ebe8c` is now 42 commits stale but the FNV/Skyrim/FO4 steady-state
numbers remain representative (no re-run warranted). Audit-bundle closeout, no milestone churn.

## Session 42 — "Interstellar": #1277 NIF translation-layer epic close + Starfield walkable-Cydonia bring-up + Disney BSDF + water caustics + R6a-stale-12 closeout  (2026-05-23 → 2026-05-28, 4cbf2e6a..dabf89b2, 162 commits)

Session 41 closed with the M27 / M47.0 / M47.1 / M30.2 Tier-3 push done; Session 42 opened with the per-game NIF/ESM translation-survey #1277 epic in mid-flight and ran five days of mixed work. The session's two largest arcs were the **#1277 epic close-out** (Tasks 1/3/4/5/6/8 land in sequence via PR #1278 plus all five children #1279/1280/1281/1282/1283) and a final-day **Starfield bring-up** that drove vanilla `Starfield.esm` from "no ESM parser at all per audit framing" to "walkable Cydonia interior with 91 698 static colliders / 93 547 entities / 7 253 unique meshes" in one sitting — empirical measurement via `sf_smoke` + `sf_parse_check` showed the existing parser already captured 99.9% of vanilla SF records, collapsing the original 7-11-session Starfield roadmap to 3-4. In between: Disney BSDF lobe shipped end-to-end (#1248-1254), water-side caustic synthesis (#1210 Phases A-E) closed the long-deferred sun-direction → water.frag → composite chain, **R6a-stale-12 closeout (`c9ad33f0`) delivered +33-50% FPS across all three benches**, the 2026-05-26 Fallout-symptom sweep closed F2-F8, and the materially-translation Stages 1-3 + canonical-material convergence + #1284 SkinSlotPool 3-step bump completed the multi-session material/skinning refactor begun in Session 38. Full audit-renderer + audit-starfield + audit-fnv + audit-runtime sweeps over the last 36 hours produced nine new tracked issues (#1285-1287, #1289-1295) and seven of them closed in-session.

- **#1277 NIF translation-layer epic closed (PR #1278 + children #1279-1283)** — Task 1 (`8d3a6861`) extract_collision per-variant dispatch + CollisionAuthoring discriminator; Task 3 (`dbabd880`) SCOL/PKIN/MOVS/MSWP GRUP gating on FO4+ GameKind with warned-once-per-record-type pattern; Task 4 (`7ffda15d`) XCLL game-size sanity warns; Task 5 (`2bd447d5`) NifVariant helpers replace raw bsver compares at 60+ sites; Task 6 (`525a2262`) ShaderFlags typed variant view; Task 8 (`294e68f1`) cross-game translation-completeness harness. Per-game translation survey doc (`ef7f946e`) + epic doc (`fd36934e`). Children: #1279 (`4e587c3d`) BSLightingShaderProperty per-variant 3-arm dispatch split; #1280 canonical material convergence (`4a96d50e` step 3b BGEM glass_enabled / `d5267792` step 3c render-side glass deletion / `2e884741` step 4 EmissiveSource discriminator); #1281 (`a1ca9a38`) cell_refr_outliers analyzer + geometry-defect triage workflow doc; #1282 (`4f3b7607`) interior directional-light gate pinned with integration tests; #1283 (`bf386879`) audit-runtime skill — headless engine telemetry diff vs baselines.

- **Starfield bring-up — `no parser at all` → `walkable Cydonia` in 5 days (#1284 / #1289 / #1291-1295 + audit + Phases 0/1)** — Phase 0 + 1 baseline tools (`sf_smoke` walker + `sf_parse_check` bridge) reveal the existing parser captures 99.9% of vanilla SF records (Starfield.esm = 11 985 interior cells + 18 424 exterior cells + 30 717 CELLs / 3 287 923 REFRs / 41 620 STAT-family base objects parsed in 4 s). Original 7-11-session roadmap → 3-4. #1284 SkinSlotPool 3-step bump (32 768 → 49 152 → 196 608 bones, cap 226 → 1 365) plus SKIN_MAX_SLOTS pinned via const-expr + `overflow_attempt_count` telemetry surfaced as `skin=L/M+S` in engine::stats. #1289 Starfield CDB consumer Phase 1 (load `materialsbeta.cdb` from `Starfield - Materials.ba2` + `.mat` path arm flips `is_pbr=true` → `MAT_FLAG_PBR_BSDF`). First-render audit at `docs/audits/SF_FIRST_RENDER_2026-05-28.md`. #1291 XCLL split off its own canonical-size set `[28, 108]` (was bucketed with FNV-era `[28, 40]` — 11 985 warns silenced). #1292 BSGeometry external `.mesh` resolves via `geometries\<hash>.mesh` canonical path (75 → 93 547 cell entities, 1 247× spawn-rate). #1294 static-trimesh fallback gate on `base_layer` not `final_layer` (the small-static-to-Clutter escalation is render-side-only; SF NIFs sub-decomposed per-LOD per-material trip the < 50 unit threshold and silently lose colliders — 0 → 91 698 colliders, `grounded=true` from frame 0). #1295 spawn-degradation diagnostic. Follow-ups filed but not yet closed: #1290 SF-D6 roadmap re-ordering, #1293 16-byte SF XCLL tail decode.

- **Disney BSDF lobe shipped end-to-end (#1248 / #1249 / #1250 / #1251 / #1252 / #1253 / #1254)** — #1248 `dielectricF0FromIor(eta)` derives Fresnel F0 from per-material IOR (was hardcoded 0.04); #1249 ports Disney diffuse (Burley retro-reflection + sheen + Hanrahan-Krueger SSS); #1250 anisotropic GGX with `deriveAxAy(roughness, anisotropic)` (degenerate to isotropic when ax==ay); #1251 documented Disney material preset table (glass IOR 1.45, copper, gold, plastic) in material.rs; #1252 splits Disney diffuse helper into separate diffuse/sheen/subsurface lobes to stop per-light sheen × π over-amplification; #1253 + #1254 input-domain clamps on `dielectricF0FromIor` (eta > 0) + `deriveAxAy` (anisotropic clamp [0, 1]). All gated on `MAT_FLAG_PBR_BSDF` so legacy NIF content stays Lambert.

- **Water caustic synthesis #1210 Phases A-E** — Phase A+B (`8a1a06b4`) plumbs `sun_direction` through `CameraUBO`; Phase C #1255 (`5f1a9158`) per-FIF `water_caustic_accum` R32_UINT image with pre-clear / post-render barriers; Phase D #1256 (`19dfc79c`) live synthesis in water.frag (`imageAtomicAdd` for sun-visibility + Snell refraction + floor ray + screen-space splat); Phase E #1257 (`c87ca9db`) composite samples + adds to direct lighting. `INSTANCE_FLAG_CAUSTIC_SOURCE` macro lift (#1234, `8c61ee8b`) from hex literal to generated header.

- **R6a-stale-12 closeout (`c9ad33f0`) — +33-50% FPS across all three benches** — Prospector 120.7 → 161.4 FPS (+33.7%) / 8.28 → 6.19 ms wall / fence 6.37 → 2.62 ms (-58.9%); Skyrim Whiterun 211.0 → 287.8 FPS (+36.4%) / fence 2.12 → 0.71 ms (-66.5%); FO4 MedTek 67.9 → 102.1 FPS (+50.4%) / 14.72 → 9.79 ms (-33.5%). Gains came from Session-41's #1195/#1196/#1197 paired bone-pose dirty gate + Session-42's #1259/#1260 (`26c60335`) blend-pipeline pre-pop fast path + off-frustum flag-assembly skip + #1258 (`30e2360f`) distinguish DrawCommand input from post-batch GPU call count + #1261/#1262 (`6368b077`) NIF dispatch Arc<str> regression + rayon serial fast path + R2 Phase B (`6d889d70`) 169 read_*_at sites migrated to SubReader.

- **2026-05-26 Fallout-symptom sweep (F2-F8)** — F2 neutral-fallback texture for null-path surfaces (`7921270e`) replaces the magenta-checker on legitimately-textureless emissive / alpha-overlay content (Prospector saloon glass-cover); F3 static-trimesh fallback synthesis from render geometry (`15016ee0`) gives FO4+ cells a working static collision pipeline without a Havok content-system decoder; F4 game-aware BSXFlags bit-5 gate (`6feac029`) — FO4 cells regain 15 NIFs that an over-eager FNV-era bit-5 cull was dropping; F5 base-form misses reclassified as ACTI/engine refs (`fec1c9af`) so the warning points at the actual class; F7 papyrus_demo dedup via `fn` items (`8def6ccb`, 5 dup warns → 0); F8 closed-upstream marker (`a1f2b7d2`); plus chrome-thugs regression revert (`5bd85713`), env_map_scale glossiness-clobber fix (`c68564d2`), BSShaderNoLightingProperty fullbright (`c351e0b6`), alpha-aware glass classification (`ed2507bf`), glass keyword unification (`4ebb427d`).

- **#1284 SkinSlotPool cap + descriptor-pool pin + spill telemetry** — FNV `FreesideAtomicWrangler` casino (densest NPC interior in FNV: Garret twins + dealers + escorts + patrons) exposed 226-slot exhaustion (34 NPCs T-pose + lose RT shadows). 3-step bump `MAX_TOTAL_BONES` 32 768 → 49 152 → 196 608 (cap 226 → 340 → 1 365); `SKIN_MAX_SLOTS` pinned via const-expression `(MAX_TOTAL_BONES / MAX_BONES_PER_MESH) - 1` to track future bumps; `MAX_PENDING_BIND_INVERSE_UPLOADS_PER_FRAME` 227 → 1 366 to match. New `overflow_attempt_count` counter + `live_slot_count()` / `max_slot()` accessors mirrored into `DebugStats::skin_pool_*` and surfaced as `skin=L/M+S` in the per-second `engine::stats` log line (`L`=live, `M`=cap, `S`=cumulative spill). Atomic Wrangler post-fix: `skin=686/1365+0` (50% headroom), zero `lack BLAS` warns. Variable-stride packing (M29.5) is the proper structural fix — this commit just buys headroom.

- **M28.5 KCC + cell-loader hardening** — door-teleporter spawn precedence + NUDGE DEGRADED diagnostic on `inward_xz.is_none()` (#1295 follow-up `dabf89b2`); static-trimesh collision pipeline gate-on-base_layer (#1294 follow-up to F3); raise skin-slot cap + WorldBound seeding at cell-loader spawn (`bb1481aa`); REFR Euler→Y-up quat via OpenMW-derived ZYX-product (`20074410`); `pick` raycast + extended `mesh.info` + in-engine console output debug commands (`9114da75`); `near` console cmd + saloon REFR dump for wall-placement triage (`d766e39e`); Phase 20 `--game <key>` profile-based archive expansion (`5218ebeb`) + Phase 20.1 process-wide effective_args singleton (`77519870`) + Phase 20.2 cell-not-found suggestions filter by substring (`47b11db8`).

- **NPC spawning + facegen + ESM coverage** — FO4/FO76 humanoid-skeleton path + FaceGen leading-data strip (`08cc2d5a`); TPLT inventory inheritance for FNV Lvl* template NPCs (`be1ce8d6`); hair + eyebrow HDPT mesh spawning at NPC build time (`740036f7`); per-NPC EYES texture override (`323e3a9c`); LVLI body_covered pre-scan (`f1fff8f2`); centralised `meshes\` prefix prepend in `extract_mesh` (`8faba954`); WATR.NNAM noise-texture path (`49e02a2a`); per-cell NAVM records from cell child GRUPs (`4e10cc75`); SCRI attached-script FormID extraction from NPC_ + CREA (`416a8df0`). M24.2 Phase 1a QUST stage + objective decoder (`9358eec3`) + Phase 1b PERK Quest/Ability/EntryPoint decoder (`17734207`).

- **Audit infrastructure + final-day audit pass** — `audit-runtime` skill (#1283) drives engine headless under `xvfb-run` + telemetry diff vs checked-in `.claude/audit-baselines/runtime/<game>-<cell>.tsv` baselines; `audit-publish` workflow refined. Final-day audit-renderer + audit-starfield + audit-fnv runs produced #1285 (MAT_FLAG_* bits 5-9 bypass generated-header lockstep — sibling of closed #1190 for bits 0-4), #1286 (BONE_PALETTE_OVERFLOW_WARNED stale doc reference introduced by today's #1284 patch), #1287 (GpuMaterial 300B vs audit-skill spec 260B), #1290 (SF-D6 roadmap re-ordering after #762 closeout), #1293 (16-byte SF XCLL tail decode follow-up). All 5 audit-renderer findings + 5 audit-starfield findings either closed in-session or filed as scoped follow-ups.

- **Material translation Stages 1-3 + canonical-material convergence** — Stage 1 (`43884931`) classify_pbr moved to import-time; Stage 2 (`7fe85158`) single PBR classifier shared parser↔runtime; Stage 3 (`ae364e29`) BGSM_ prefix dropped from material-feature flags → MAT_FLAG_* (renames cascade across 4 shaders); BGSM spec-glossiness → metallic-roughness translation layer (`31c99bb3`); MAX_MATERIALS 4096 → 16384 with overflow surfaced via mem stats (`7823eb59`). #1241 BSLSP PBR scalars at import; #1242 FO4_ENV_SCALE → FO4_DLC_UPPER rename + docstring rewrite; #1243 WaterShaderProperty consumer wired at import (FO3/FNV legacy); #1244 BSShaderPropertyBaseOnly consumer; #972 TXST HasModelSpaceNormals routing for direct-TXST REFRs; #1125 skyTint miss-fallback gated on is_exterior for interior cells; #1227 GpuCamera.rt_flag post-TLAS patch to kill 1-2-frame cell-load warmup flash; #1235 SceneFlags parity at cell-loader spawn boundary; #1228 missing_blas counter split by cause (skinned / rigid / ssbo_evicted); #1226 TLAS-scratch shrink wired with TLAS-calibrated slack (was dead code).

- **NIF parser stability + perf + tech-debt** — #1263 + #1265 (`dd02ad3f`) BSGeometry bulk-read + NiTriShape tangents `mem::take`; #1261 + #1262 (`6368b077`) NIF dispatch Arc<str> regression + rayon serial fast path; #1267 (`4b70227b`) extract 4 free fns from main.rs to drop under 2000-LOC ceiling; #1268 (`c82d1fd9`) migrate 3 ImageSubresourceRange stragglers to descriptors.rs helpers; #1266 (`a65fbf3a`) stale dispatches_skipped doc-comments rewritten to past tense; #1269 / #1270 (`3d1307d5` / `4ff28e8b`) depth + cycle guards on import walkers + recursion-depth guard on Pratt expression parser (SAFETY DIM3 audit closeout); #1247 (`88cd8792`) dhat-gated allocation-bound regression test for NIF parser; #1245 / #1246 (`8490d829` / `a56c9e71`) ragdoll.rs uses allocate_vec + `#[must_use]` on read_pod_vec wrappers; #1232 (`293db681`) empty BSGeometry tangents → synthesize_tangents_yup (Starfield Mikkelsen fallback); #1104 (`38ba5506`) UV-mirror handedness in derivative-based TBN reconstruction; #1233 (`12775607`) audit-renderer Dim-16 DBG_* lockstep anchor; #1236 / #1237 (`94e78b9f`) R7 scheduler access surface extended to exclusives; #1238 (`54ea11c0`) Scheduler stage-order pin across all 5 stages; #1239 Oblivion NiPSysEmitter version gate; #1240 NiTextureEffect NiDynamicEffect base gate; audit-skill anchor refresh (`89c224cb`); coverage-aware splat-layer cap (`aa8238e1`, #470 follow-up).

- **Renderer perf instrumentation Phase 0-19.7** — debug-ui Phase 0 MetricsSnapshot foundation (`ffa9be47`) → Phase 1 protocol extensions → Phase 2 server handlers + load queue → Phase 3 ratatui TUI for byro-dbg → Phase 4a/4b egui overlay + Vulkan integration + panels populated → Phase 5 game profile registry → Phase 6/7/8 instrument 4 uninstrumented GPU passes + bracket remaining 5 + surface CPU-side frame timings → Phase 9 bracket acquire + between-frames gap → Phase 10 split between_frames into atw phases → Phase 11 per-system scheduler timings → Phase 12 opt-level=3 for math crates in debug → Phase 13 present mode override + log → Phase 14 drive render from about_to_wait → Phase 15 split render_one_frame into three phases → Phase 16 workspace debug opt-level=1 (Bevy pattern) → Phase 17 Skyrim candle/chandelier flicker → Phase 18 flame-node offset for ESM-fallback lights → Phase 19 spend freed GPU budget on RT quality → Phase 19.5/19.6/19.7 calm + halve + revert Phase 18 flame-offset (false-positive on Sleeping Giant Inn upper-shelf candle).

- **Misc renderer + scene fixes** — VUID-vkQueueSubmit-pSignalSemaphores-00067 revert to per-swapchain-image `render_finished` semaphore (`548c1b69`); ambient fill decoupled from light count to lift crushed interior floor (`636bcc96`); GI bounce fade across rtLOD boundary (`9873add6`); effect-shader surfaces default `z_write=false` for FO4 god-ray layering (`3cbee461`); per-light falloff_exponent + standardized attenuation contract (`fc338d90`); water-pipeline Vulkan validation errors surfaced by Riverwood (`1bb99e8c`); insert papyrus_demo::PlayerEntity + QuestStageState at scene setup (M47.0 regressions `46ae7b03` / `ec8d924d`); Force mip 0 on sun-sprite sample in compute_sky — fix pixelated sun disc (`8b5d77c1`); Fix #877 split pre_parse_cell into serial extract + parallel parse phases (`ba646f8b`); Fix #1128 skip Drop debug_assert during panic-unwind across 4 sites; Fix DIM21-NEW-01 + DIM21-NEW-02 (`a9bbe8d1`) correct 4 drifts in 2026-05-24 audit artifacts; Phase B debug enrichment — `mesh.info` dumps PBR override state + ground-truth material table (`9d7e9eea`); DBG_BYPASS_VERTEX_COLOR + DBG_DISABLE_AO bisect bits (`cafc2ad8` / `f92fce36`); FogVolume ECS component for M55 volumetric driver (`711d2f47`); dump_transforms + cell_rot_sweep + cell_refr_outliers + sf_smoke + sf_parse_check + d5_starfield_import diagnostic examples.

Net: tests 2457 → 2628 (+171); LOC non-test ~192 906 → 210 226 (+17 320); LOC total ~204 480 → 222 383 (+17 903); source files 484 → 549 (+65); workspace members 20 → 21 (+1 from `byroredux-debug-ui`, the renderer perf-instrumentation TUI/egui-overlay crate landed Phase 4a, `06af4698`); open issue dirs 1179 → 1184 (+5). **Bench-of-record advanced from `d0b52bd5` (120.7 / 8.28) to `a9bbe8d1` (161.4 / 6.19 / 287.8 / 102.1) via R6a-stale-12 closeout — biggest single-session perf bump in months at +33-50% FPS across all three benches. `a9bbe8d1` now 112 commits stale (well past the 30-commit gate). R6a-stale-13 trigger fires in Known Issues; post-bench commits touch SF / NPC / audit / KCC surface, not the FNV/Skyrim/FO4 steady-state hot path — bench refresh expected to hold within noise on Prospector + Whiterun; #1294 collider gate change may shift MedTek slightly.** Session arc: a 162-commit, 5-day push that simultaneously closed the #1277 NIF translation-layer epic + all 5 children, brought Starfield from "no parser per audit framing" to "walkable Cydonia" by exploiting the parser the audits had been claiming didn't work, shipped Disney BSDF + water caustics + R6a-stale-12 (+33-50% FPS), and drained the Fallout-symptom + audit-publish queues. The Starfield arc is the marquee: 5 fix-issue runs (#1289 / #1291 / #1292 / #1294 / #1295) covering CDB consumer + cell-lighting size + mesh-resolution + collider gate + spawn diagnostic, each surfaced by the previous one's render attempt, took the spawn rate from 0.27% (75 of 27 898 REFRs) to 99.7% (93 547 entities + 91 698 colliders) in a single session.

---

## Session 41 — "Whiplash": Renderer perf-instrumentation tail + M40 P2 cell-swap + M28.5 KCC player + Tier-3 milestone push (M27 + M47.0 + M47.1 + M30.2)  (2026-05-21 → 2026-05-23, e5774b19..4cbf2e6a, 65 commits)

Session 40 closed with R6a-stale-11 just shipped at `d0b52bd5` and bench-of-record refreshed to Prospector 120.7 FPS / 8.28 ms. Session 41 opened the same evening picking up the #1194 follow-on work (per-bracket TIMESTAMP reads to stop Whiterun hanging on the unwritten BLAS_REFIT query), then ran three days of mixed work: M40 Phase 2 interior↔exterior cell-swap orchestration so doors actually load the destination cell, M28.5 kinematic character controller so the player walks with gravity + collide-and-slide instead of fly-cam-only, a 13-issue NIF/BSA correctness bug-bash that drained the Session-40 audit-publish queue, the #1147 PBR / SSS / model-space-normals shader-flag gating that closes the FO4-D6-003 BGSM-flag wiring trilogy, the #1156 Option-C ritual change codifying `.claude/issues/<N>/ISSUE.md` as an immutable snapshot, and on the third day a Tier-3 milestone push that shipped four milestones (M27 declared-access scheduler, M47.0 event hooks runtime, M47.1 condition eval, M30.2 full `.psc` → AST parser) across 16 commits. The Tier-3 push unblocks M47.2 (Papyrus transpiler) — the M30 expression parser couldn't yet eat a real `.psc` file, and event/condition runtimes had no consumers until R5's `papyrus_demo` got wired into cell-loader spawns.

- **Renderer perf-instrumentation tail + R6a-stale-11 closure (#1194 / #1195 / #1196 / #1197 / #1198 / #1226 / #1228 / #1159 / #1160)** — #1194 GPU timer landed at Session 40 close hung Whiterun on frame 2 because `get_query_pool_results(WAIT)` blocks indefinitely on unwritten TIMESTAMP queries; Whiterun's BannerredMare cell lands six named NPCs in first-sight on frame 1 so BLAS_REFIT never wrote, and frame 2's read deadlocked. Fix at `d0b52bd5` switches to per-bracket reads gated on `active_bits` (b768dc8c docs the R6a-stale-11 closeout). #1195 + #1196 (`57c34c7f`): skin compute dispatch + per-entity BLAS refit both gated on bone-pose hash dirtiness — pose unchanged → both skipped. #1197 (`946e95f9`, today): `vkUpdateDescriptorSets` skipped when the bound `(input_vb, output_vb)` pair already matches the cached descriptor binding for that frame-in-flight; eliminates redundant per-frame writes on static skinned entities. Sibling LOWs from the same audit bracket: #1198 (`27478774`) bumps `MAX_PENDING_BIND_INVERSE_UPLOADS_PER_FRAME` from 16 → 227 to match real first-frame skinned-mesh count on FNV cells (was silently capping); #1226 (`cf3d8ec6`) wires the TLAS-scratch shrink path with TLAS-calibrated slack so dead code becomes live; #1228 (`289fb07a`) splits `missing_blas` counter by cause (skinned / rigid / ssbo_evicted) so future regressions point at the actual subsystem. #1159 (`84fa529d`): SVGF nearest-tap fallback masks bit 31 like the bilinear loop — without the mask, ALPHA_BLEND_NO_HISTORY mesh-id encoded fragments leaked stale history. #1160 (`54814e1d`): DST-side `BOTTOM_OF_PIPE → NONE` Vulkan-sync migration in the last barrier site that still used the deprecated stage.

- **Renderer audit closeout — dims 8 / 10 / 13 / 16 / 17 + AUDIT_INCREMENTAL_2026-05-22** — audit artifacts filed: dims 8 + 10 (`5c5a435d`), dim 13 caustics + dim 16 tangent-space (`docs/audits/AUDIT_RENDERER_2026-05-23_DIM13.md` + `DIM16.md`, both uncommitted), dim 17 water (`DIM17.md`, uncommitted), and a self-incremental audit (`e4598968`) that drained ID-3 / ID-4 / ID-5 doc-update findings into one commit. The 5/23 dim runs each filed three NEW issues which became #1232 / #1233 / #1234 (issue dirs present, GitHub issues opened by `/audit-publish` runs earlier today).

- **M40 Phase 2 — interior↔exterior cell-swap orchestrator (`f6b9911a` / `1e92a471` / `a7cc9184`)** — Stage 1 plumbs `DoorTeleport` extracted from REFR XTEL sub-records into `PlacedRef` (destination form-id + position + rotation triple); reverse-lookup helper `cell_for_refr_form_id(form_id) → Option<CellRef<'_>>` lets the orchestrator resolve the destination cell from the door's target REFR without re-walking the masters. Stage 3a wires the interior-side: `script.activate <door_id>` (Phase 4 console command from M47.0) hits an interior↔interior door, the orchestrator tears the source cell down and loads the destination through the existing `load_cell_with_masters` path. Stage 3b extends to interior↔exterior — destination resolves to `(wrld, grid)` instead of an interior `CellRef`, triggers `load_exterior_grid` with the same radius the engine launched with. Door-teleporter spawn placeholder for cells without authored doors landed in the M28.5 follow-up (`826d3cfb`) so the developer can demonstrate the swap from any test cell.

- **M28.5 — kinematic character controller (`65adad60` / `610b6ae0` / `75474e71` / `a787c0d2` / `cfc52e1c` / `0b0c2f67` / `826d3cfb` / `525c690c` / `52b99dda` / `d89bd5aa`)** — replaces fly-cam-only with a real first-person walk path. Rapier3D `KinematicCharacterController` with gravity + collide-and-slide + jump impulse + autostep; dynamic-AABB capsule rescale (`75474e71`) so the collider tracks animation pose instead of a hard-coded box; vanilla-Skyrim capsule size (1.8 m × 0.35 m radius, `a787c0d2`) replaces the prior tuned-for-fly-cam ghost capsule, plus ray-cast spawn that fires a downward probe from the cell-load anchor and snaps the player to the first hit instead of falling through the floor. #1230 void-fall slip-through (`cfc52e1c`): when the cell-load ray missed (placement above the architecture mesh's AABB but outside any collider face), the player landed in `Vec3::Y * 1000` and slid into the void; fix expands the probe to a 1m radius cylindrical sweep before falling back to fly-cam. Companion lifecycle work: `525c690c` unifies collider spawn paths via `ContactConfig + CharacterKinematic` (was three duplicated call sites); `52b99dda` enables Vulkan 1.3 `synchronization2` device feature (needed by the renderer-side cleanup); `d89bd5aa` drops a dangling `VARIABLE_DESCRIPTOR_COUNT` flag from the bindless layout that crept in during an earlier refactor. Walk / fly toggle on `T` and a door-teleporter spawn for un-doored test cells land in `826d3cfb` alongside `TriMesh::FIX_INTERNAL_EDGES` for collision-mesh quality. Cell-load failure now falls back to FlyCam (`610b6ae0`) instead of hard-erroring.

- **NIF / BSA correctness 13-issue bug-bash (#1148 / #1179 / #1180 / #1182 / #1184 / #1186 / #1201 / #1202 / #1203 / #1204 / #1205 / #1206 / #1207 / #1208 / #1209 / #1225)** — drained the Session-40 `/audit-publish` queue. **BSGeometry / SkinAttach (Starfield):** #1209 (`13d90aba`) — Stage-A iterates every LOD slot (was `first()`-only — silently dropped LOD1+ geometry); #1203 (`02941317`) — `skin_instance_ref` resolves via the `BsSkinInstance` chain rather than direct deref (matches Skyrim+ ARMA→ARMO indirection). **NiVertexColorProperty (FO76):** #1208 (`57819076`) — inherited NiVertexColorProperty consumed only when the child block has no own material data, preventing the prop's vertex_color flag from clobbering BGSM-derived flags. **BSEffectShaderProperty (FO76):** #1205 (`3c1bb9d3`) — captures the post-FO4 quintet (`emissive_color`, `emissive_multiple`, `falloff_*`) onto `BsEffectShaderData` (was silently truncated by the BSVER stopcond). **BsTriShape (Skyrim SE):** #1204 (`648fc86a`) — SSE-reconstructed BSTriShape routed through `synthesize_tangents` in Y-up tangent space (was Z-up, lighting was wrong on every SSE-reconstructed mesh); #1207 + #1206 (`d58361b4`) — `BsTriShapeKind` discriminator surfaced on `ImportedMesh` so downstream consumers can tell skinned-reconstructed from native. **Alpha cascade (FO76 + SF):** #1201 + #1202 (`56543b4d`) — alpha-property cascade gated on `alpha_property_consumed` flag (was double-applying when both an explicit NiAlphaProperty and a BGSM alpha override fired). **Starfield BA2:** #1184 (`a9d1dca5`) — corpus-wide sweep regression test (was missing a per-version sweep, catches future v2/v3 regressions); #1186 (`8e3728e0`) — logs trailing extra-header bytes on v2/v3 (was silently dropping post-header padding the bsverify tool now diffs). **SCOL / PKIN recursion (FO4):** #1180 + #1182 (`c5a2f1f4`) — PKIN→SCOL and SCOL-of-SCOL recursion under a shared depth cap (was infinite-recursing on circular references in `Fallout4 - Meshes.ba2`); #1179 (`22c09789`) — synthetic-bytes coverage for `parse_movs_group` walker (no real-data probe was hitting that arm). **BGSM template resolver (FO4):** #1148 (`5d3b2e9f`) — cycle-aware template resolver replaces the depth-limited recursion (was bailing at depth 5 on legitimate 7-deep BGSM chains in vanilla FO4 architecture). **Zero-mesh observability (#1225, partial / `31258c6e`):** branches the zero-mesh diagnostic warning by path pattern so PreCombined `_oc.nif` files (legitimately zero-mesh until the CSG companion ships) don't pollute the log alongside real parse failures. **Audit-skill anchor maintenance (`2b79a2ac`):** 12+ re-anchored stale path / line refs from #1229 / #1200 / #1185 across audit skill files.

- **#1147 / FO4-D6-003 Phase 2b — shader-side BGSM-flag gating (`fe22e64c`)** — closes the FO4-D6-003 trilogy filed at Session 38. Phase 1 forwarded `pbr` / `translucency` / `model_space_normals` flags from BGSM into `ImportedMesh`; Phase 2a routed them into `GpuMaterial.material_flags` (Session 40 closeout); Phase 2b gates the three corresponding shading paths in `triangle.frag` on those flag bits. Without Phase 2b, every FO4 GpuInstance ran the PBR/SSS/MSN paths regardless of authored BGSM intent (most materials don't want PBR; pre-FO4 content never authors it). Live via `MAT_FLAG_PBR / MAT_FLAG_SSS / MAT_FLAG_MODEL_SPACE_NORMALS` in the generated shader include — single source of truth across the four shaders that read `material_flags`.

- **#890 Stage 2c — BSEffectShaderProperty greyscale-to-palette LUT (`7eb137b5`)** — the parser-side palette extraction landed at #890 Stages 1+2a/b in earlier sessions; Stage 2c wires the consumer: triangle.frag now samples `greyscale_to_palette_lut` (set 2 binding 12) when `MAT_FLAG_GREYSCALE_TO_PALETTE` is set and remaps the alpha-derived greyscale value through the per-effect palette texture. Closes the long-tail "FO76 effect shaders render as flat colours" gap.

- **#1156 Option C — immutable-snapshot semantics for `.claude/issues/<N>/ISSUE.md` (`7cc8a2e3`)** — codifies the rule that `ISSUE.md` is a snapshot of the issue *as filed*, not a live mirror. GitHub is the authoritative source for current state. Audit-publish skill + fix-issue skill both updated to drop `State:` / `Status:` fields from the snapshot body, and downstream audits that need live state query `gh issue view <N> --json state` instead of reading the local file. Documents the convention in three skill files so future runs don't drift back.

- **#1211 / #969 / #1197 `/fix-issue` triplet (today, `e5544e5e` / `c014e4e0` / `946e95f9`)** — three independent targeted fixes ahead of the milestone push. #1211 REN-SAFETY: `draw_frame` guards against `framebuffers[0]` panic when prior swapchain recreate failed (surface loss path) via early return; source-string regression test pins the guard. #969: Oblivion MGEF lookup keyed by FormID, but the engine uses 4-char EDID codes — `magic_effects_by_code: HashMap<[u8; 4], u32>` secondary index added to `EsmIndex`, categories bump 93 → 94. #1197 covered above under perf-instrumentation.

- **M27 — declared-access parallel scheduler (`a9810d40` / `05fe2bac`)** — Phase 1+2: all 12 parallel-stage systems now declare reads/writes via `add_to_with_access` instead of the unannotated `add_to`. Per-system `Access::new().reads::<T>().writes::<U>()` chain explicit at the registration site. Phase 3: four runtime-mutually-exclusive systems re-staged as exclusive (audio + spin + character-mode dispatcher + player_controller_system that branches PlayerMode → fly_camera vs character_controller). `sys.accesses` console command reports **0 unknown / 0 conflicts** — was 13 unknown + 4 conflicts before the migration. R7 closed two sessions ago opened the door; M27 walked through.

- **M47.0 — Event hooks runtime, 6 phases (`6c51af55..505bbc57`)** — R5 closed two sessions ago with "go ECS-native"; M47.0 wires the verdict into the engine. Phase 1: `papyrus_demo::register` called from `scripting::register`, 8 dispatcher systems registered as exclusive in Update stage. Phase 2: `ScriptRegistry: HashMap<String editor_id, ScriptSpawnFn>` resource — `defaultRumbleOnActivate` lands as the first registered spawner; the three R5 property-bearing demos defer to VMAD-decode (M47.2 territory). Phase 3a: `EsmIndex::base_record_script(base_form_id) → Option<u32>` walks ACTI / CONT / TERM / ITEM record maps. Phase 3b: `spawn_placed_instances` return type changes `usize → (EntityId, usize)` so the cell loader can call `attach_script_for_refr` per spawned REFR — three-stage lookup `base_record_script → index.scripts → ScriptRegistry → spawn_fn`, then inserts `OnCellLoadEvent` marker. Phase 4: `script.activate <entity_id>` console command (gameplay-driven use-key + raycast deferred to M28.5 input wiring as out-of-scope). Phase 5: `OnCellLoadEvent` (real emit), `OnTriggerEnterEvent { triggerer }` (deferred to Rapier sensor wiring), `OnEquipEvent { wearer }` (deferred to M41 equip pipeline). Phase 6: 5 e2e tests in `papyrus_demo/tests.rs` walking the full Phase 1-5 chain on synthetic entities. Design doc at `docs/engine/m47-0-design.md`. The two structurally-registered-but-not-yet-emitted markers (OnTriggerEnter, OnEquip) are M47.0.x follow-ups that touch separate subsystems.

- **M47.1 — Condition eval, 4 phases (`ea9d0cfa` / `0a835e3e` / `2f4cddbe`)** — Papyrus condition lists (CTDA sub-records) now evaluable against world state, replacing the placeholder `require_done` / `forbid_done` Vec<u16>s. Phase 1: `crates/plugin/src/esm/records/condition.rs` — `Condition` / `ComparisonOp` / `RunOn` / `ConditionValue` / `ConditionList = Vec<Condition>` types + `parse_ctda(sub) → Option<Condition>` handling both the 28-byte FO3/FNV layout and the 32-byte Skyrim+ layout. Type byte: bit 0 = OR, bit 2 = Use Global, bits 5-7 = comparator. Phase 2: `crates/scripting/src/condition.rs` — `ConditionFunction` enum with 7 working arms (GetActorValue, GetDistance, GetStage, GetStageDone, GetFactionRank, GetIsID stub, HasPerk stub) + `ConditionContext { subject, target, combat_target, linked_reference }` + `evaluate_function`. Phase 3: OR-precedence evaluator (`evaluate`) — the load-bearing Bethesda quirk where `A AND B OR C AND D` parses as `A AND (B OR C) AND D` (consecutive `or_next=true` flags chunk into a block, OR-evaluate with short-circuit, AND-combine across blocks). Two load-bearing OR-precedence regression tests pin the wire format. Phase 4: `papyrus_demo/quest_advance.rs` migrated from `require_done: Vec<u16>` + `forbid_done: Vec<u16>` to `conditions: ConditionList`; `da10_main_door()` builder constructs CTDAs with `GetStageDone(quest=owning, stage=37/40)`; system calls `evaluate_condition_list`. First consumer in place — M47.2 transpiler will emit ConditionList builders directly.

- **M30.2 — Full `.psc` → AST parser (`ab0eee96` / `4cbf2e6a`)** — M30 Phase 1 shipped the logos lexer + Pratt expression parser two sessions back; M30.2 is the rest. New `crates/papyrus/src/parser/stmt.rs` — `parse_stmt` dispatcher covering Return / If / While / VarDecl / expression-or-assign / Block, with speculative type-vs-expression disambiguation via `pos()`/`error_count()`/`restore()` parser helpers. **Load-bearing fix during dev**: `parse_return_stmt` initially used `peek()` (which silently skips Newlines) instead of `peek_raw()`, so it always called `parse_expr` even on a bare `Return` followed by EndEvent — switched to `peek_raw()` and the bare-Return case worked. New `crates/papyrus/src/parser/script.rs` — `parse_script` driver + `parse_script_header` + `parse_script_item` dispatcher covering Function / Event / Property / State / Struct / Group / Import, with per-item error recovery via `skip_to_next_line` and doc-comment handling via `skip_newlines_collect_doc`. Public `parse_script(source) → Result<(Script, Vec<ParseError>), Vec<ParseError>>` API in `lib.rs` returns the partial AST + recovered-error list on tolerant callers and a flat error vec on hard failures. **`crates/papyrus/tests/r5_round_trip.rs`** validates all four R5 source `.psc` files (`defaultRumbleOnActivate`, `DA10MainDoorScript`, `MG07LabyrinthianDoorScript`, `DLC2TTR4aPlayerScript`) parse end-to-end with zero recovered errors — these are the exact scripts R5 hand-translated, so every grammar feature M47.2's transpiler will need exists in the test bed. M30.2 closes the M30 milestone and unblocks M47.2 (Papyrus transpiler).

Net: tests 2310 → 2457 (+147 — M30.2 stmt+script tests +22, M47.0 phases 1-6 +18, M47.1 phases 1-4 +20, M27 access-declaration tests, NIF/BSA bug-bash regression pins, M28.5 KCC tests, M40 P2 cell-swap tests, plus the renderer perf-instrumentation regression coverage from #1194 follow-up / #1195 / #1196 / #1197); LOC non-test ~182 848 → ~192 906 (+10 058 from M47.0 ScriptRegistry + papyrus_demo wiring + M47.1 condition.rs + parser/stmt.rs + parser/script.rs + r5_round_trip + M40 P2 orchestrator + M28.5 KCC + 13-issue NIF/BSA bug-bash); source files 471 → 484 (+13 from parser/stmt.rs + parser/script.rs + condition.rs + scripting/registry.rs + r5_round_trip.rs + cell_loader splits + M28.5 controller + scattered ECS additions); workspace members stable at 20; open issue dirs 1169 → 1179 (+10 from `/audit-publish` dim 13/16/17 — three NEW × three audits ≈ #1232/#1233/#1234 plus tracker dirs for fix-issue runs). **Bench-of-record stays at Prospector 120.7 FPS / 8.28 ms `d0b52bd5` (2026-05-21) — now 63 commits stale, past the 30-commit gate. R6a-stale-12 trigger fires in Known Issues; the M27 scheduler restage + #1195/#1196/#1197 skin-chain optimisation + #1147 shader-flag gating + #1160 sync migration all hit Prospector's hot path. Re-run scheduled for next session, against HEAD `4cbf2e6a`.** Milestone tally for the session: 4 milestones closed (M27, M47.0, M47.1, M30.2), Tier 3 (Quests & dialogue) materially unblocked — M47.2 transpiler can now consume the M30.2 AST and emit the M47.0 marker + M47.1 ConditionList shapes. M47.0 known follow-ups: OnTriggerEnterEvent emit site (Rapier sensors), OnEquipEvent emit site (M41 equip pipeline), gameplay-driven activate (use-key + raycast on top of M28.5 input).

---

## Session 40 — "The Bone Collector": FO4 PreCombined Mesh pipeline + legacy-compat audit full closeout + M29.5/6 GPU bone palette  (2026-05-19 → 2026-05-21, 7d6e2bfb..18cfd62f, 37 commits)

Session 39 closed with the concurrency audit's HIGH+MEDIUM tier shipped and bench-of-record refreshed to `b5726a18`. Session 40 opened with the user asking to "render Diamond City Dugout Inn," which surfaced the FO4 PreCombined Mesh gap end-to-end: walls + floors + ceilings absent because the CK absorbs architecture REFRs into baked `_oc.nif` files this engine had never parsed. The session split into three threads — the FO4 PreCombined Mesh shipment + its post-mortem-driven legacy-compat audit + that audit's full 13/13 closeout, the M29.5 → M29.6 GPU bone-palette milestone (compute pass + persistent SSBO with slot pool + three hotfixes), and a long tail of independently-filed audit-finishers (renderer, NIF parser, ESM, tech-debt) that all happened to mature this week.

- **FO4 PreCombined Mesh pipeline end-to-end (#1188 → #1220 → #1221 / #1222)** — three-leg shipment of the CK's per-cell-tile architecture bake. Leg 1 (interior, `eeddc81b`): CELL parser surfaces `XCRI` (precombined-mesh hash list) + `XPRI` (absorbed-REFR form-IDs) on `CellData`, `PlacedRef` grows `form_id` distinct from `base_form_id`, new `byroredux::cell_loader::precombined::spawn_precombined_meshes` walks the hash list and spawns Architecture-layer entities at cell-local identity; `load_cell_with_masters` runs precombined FIRST then conditionally honours `cell.absorbed_refs` only when the spawn count is non-zero (mirrors Bethesda's `bUseCombinedObjects=0` fallback). Vanilla FO4 currently takes the fallback path: `_oc.nif` BSTriShape blocks ship `num_vertices=0` because the actual geometry lives in a `Fallout4 - Geometry.csg` companion blob we don't yet parse — until then the cell loader correctly renders every architecture REFR individually instead of producing a void floor. Diamond City Dugout Inn verified: 833 entities, 157 lights, 530 textures, 667 draws @ 267 wall-FPS. Leg 2 (#1220 / `62528667`): exterior CELL walker in `wrld.rs` lifts the same XCRI/XPRI sub-record arms from `walkers.rs:158-204` — the original commit's "interior-only" comment was factually wrong; 124,871 entries in `Fallout4 - MeshesExtra.ba2` are mostly Commonwealth exterior tile precombines. Leg 3 (#1221 + #1222 / `1ed8dc0b`): exterior loader gets the same Phase-3a `spawn_precombined_meshes` call + conditional-absorption gate; `spawn_precombined_meshes` grows a `cell_origin: Vec3` parameter (interior passes `Vec3::ZERO`, exterior passes `cell_grid_to_world_yup(gx, gy)`). Post-mortem at `docs/audits/POST_MORTEM_2026-05-19_PRECOMBINED.md` documents why the 2026-05-18 FO4 audit (D4) missed this — the architecture-record checklist (SCOL/MOVS/PKIN/TXST) didn't enumerate XCRI/XPRI/XCWT. Saved as memory feedback at `~/.claude/projects/.../feedback_fo4_precombined.md` for future FO4 / FO76 / Starfield cell-render audits.

- **AUDIT_LEGACY_COMPAT_2026-05-19 — 13/13 NEW findings closed across 6 commits** — full sweep across all 6 dimensions filed at `docs/audits/AUDIT_LEGACY_COMPAT_2026-05-19.md` (4 HIGH / 1 MEDIUM / 8 LOW), then drained over the session. **Dim 1 spawn-site plumbing** (`4524eb47`, #1212 / #1213 / #1214): three components existed in `crates/core/src/ecs/components/` but were never inserted by the cell-loader spawn site. `FormIdComponent` now interns via `FormIdPool` (newly registered as a world resource in `main.rs`) and attaches to the placement root — `prid <fid>` console, debug-server inspect-by-formid, future Papyrus `ObjectReference` resolution all now work for cell-loaded REFRs; `LocalBound` per-mesh insert seeds the bounds-propagation system (was a no-op pre-fix); `BSXFlags` plumbed through `CachedNifImport` (5 ctor sites updated in lockstep, compiler-enforced). **Dim 2 zero-mesh observability triad** (`ba3fbc29`, #1215 / #1216 / #1217): `parse_and_import_nif` + `load_nif_bytes` emit warn when NIF parses cleanly but yields zero contribution; `BsTriShape::parse` emits debug for `num_vertices == 0 && data_size == 0 && !is_skinned`; precombined cache-hit on zero-mesh entry emits debug. The Dugout Inn debugging that took multiple sessions now produces a self-explanatory log at default level on the first cell load. **Dim 2 + Dim 4 documentation/correctness** (`0d3c3011`, `49202d1a`, `87325ac6`): CLAUDE.md parse-rate snapshot refreshed to 2026-04-27 numbers + ROADMAP.md designated authoritative + paragraph restructured so future audits won't refile snapshot drift (#1218); one-shot warn on ambiguous `(V20_0_0_4, user_version=11, _)` NifVariant tuple with regression test pinning the Oblivion routing (#1219); NiFogProperty documented as deliberate non-dispatch at three sites (parser docstring + walker comment + audit-legacy-compat skill checklist) so future audits don't refile (#1224). **Dim 3/Dim 4 ESM + parser correctness** (`02fa071e`, `18cfd62f`): unconditional synthetic-bytes fixture covers FO4 TXST/SCOL/PKIN/MSWP dispatch in default CI without on-disk Fallout4.esm (#1181, `parse_real_esm.rs` goes 0 passing + 6 ignored → 1 + 6); `BSLightingShaderProperty::parse` stops the bogus `env_map_scale` duplicate-read at BSVER=130 — empirical 6455-block corpus sweep confirmed every vanilla FO4 BSLSP drifted -4 (audit's "precombined-specific" hypothesis was wrong; bug was general), and the `FO4_ENV_SCALE = 140` constant's docstring claim about wetness was a false lead (dropped Starfield Meshes01 1.4pp when attempted), so the fix hardcodes `env_map_scale = 0.0` in wetness across all BSVER (#1223). All four corpus sweeps (FO4 / FO76 / Starfield / Skyrim SE) parse-rate floors held post-fix.

- **M29.5 → M29.6 GPU bone palette (#1191 / #1192 / #1193 + cleanup)** — M29.5 lands the GPU bone-palette compute pass (`4ac5ee8f`) replacing the host-side per-frame upload; orphaned `bone_staging_buffers` + `upload_bones` path dropped (`427cdb69`). M29.6 promotes the bone-palette buffer to a persistent SSBO with a per-entity slot pool (`5be66790`), then hotfixes three regressions in one bundle (`8ea8d61d`): slot-0 init was uninitialised on first dispatch (#1191), pending re-queue dropped slots on `clear()` (#1192), bounds assert fired on stale slot pointer (#1193). M29 phase 3 GPU-skinning track holds — bench-of-record at `b5726a18` not invalidated (skinned BLAS refit is still gated by the LRU eviction policy that landed pre-Session-39).

- **NIF parser correctness tail (#1175 / #1183 / #869 / #1176 / #1177 / #1178 / #762)** — `BSLightingShaderProperty` Backlight Power gate was logically inverted (`82b7be9a`, #1175 — `rim >= FLT_MAX` is the sentinel for "backlight follows"); Root Material sidecar string captured into `root_material_path` (`325db725`, #1183) so the importer can fall back when `net.name` is an editor label and the stopcond didn't fire. `NiWireframeProperty` wired to a `LINE` pipeline variant (`e3c54a32`, #869 part 1/2); `NiShadeProperty.flat_shading` consumed in the fragment shader (`fc126e80`, #869 part 2/2). BA2 DX10 mip start_mip monotonicity assertion added (`885532b8`, #1176); `archives.md` DDS reconstruction docs refreshed vs #593 / #594 (`7914daa0`, #1177); SCOL VMAD presence now scanned and plumbed through to `StaticObject.has_script` (`fef653be`, #1178). Starfield CDB (component database) reader shipped (`c99d7803`, #762) — closes the long-standing Starfield material-file path question by surfacing the per-component texture/property indirection.

- **Renderer detail fixes (#1164 / #1166 / #1190 / #1199 / #952 / #1118 / #1187)** — SSAO bind-failure now pushes allocation before bind (`e317c0c9`, #1164); bloom-vs-TAA wiring comment corrected (`57b24b00`, #1166, doc-only); `inst.flags` + `MAT_FLAG_*` bits routed through the generated shader include (`0f00b338`, #1190 / TD4-NEW-01); `unload_cell` no longer wipes worldspace-scoped weather/sky resources (`39ca4bee`, #1199); `reset_fences` moved to immediately-before `queue_submit` (`0f9dc8eb`, #952); `tri_shape.rs` (1875 LOC) split into per-topic siblings (`a5aa5768`, #1118 / TD9-005, post-Session-35 monolith-split pattern continues); `water.vert` GpuInstance path comment updated post-Session-34 (`8539b656`, #1187).

- **Oblivion ESM coverage (#967 / #968)** — `parse_race` extended with Oblivion-shape DATA + sub-records per OpenMW reference (`98748064`, #967); CLAS DATA decode handles both 52- and 48-byte variants per empirical probe (`bdbab7d8`, #968). Closes two of the three Oblivion ESM gaps surfaced by the 2026-05-12 OBL-D3 audit.

- **Tech-debt + audit-skill maintenance (#1189 / `1d08cb72` / `ac849daf` + audit artifacts)** — `#1189` (TD7-NEW-01 / TD10-NEW-01): 12 audit-skill backticked refs to `byroredux/src/render.rs` redirected to `byroredux/src/render/` submodules post-Session-39 split (`5686882a`). Audit artifacts filed during the session: AUDIT_RENDERER_2026-05-19 dims 11+14 (`a468a2d3`); AUDIT_RENDERER_2026-05-19 dims 15+17 + safety + tech-debt audits (`d2fc0a20`, `1d08cb72`); Starfield compat audit (`1d08cb72`); audit-renderer Dim 17 checklist gains water-side-caustic status item as a `#1210` tracking inoculation (`ac849daf`). M38-Phase-2 water-side caustic implementation (#1210) explicitly deferred — milestone work, not /fix-issue scope.

Net: tests 2264 → 2310 (+46 — Dim 1 spawn-site insert smoke from the FormIdPool / LocalBound / BSXFlags additions, Dim 2 observability surfaces, FO4 fixture, BSLSP regression, version-routing pin, exterior XCRI/XPRI parse, plus M29.5/6 hotfixes); LOC non-test ~178 011 → ~182 848 (+4 837 from the FO4 PreCombined Mesh pipeline + M29.5/6 GPU bone palette + CDB reader + NIF parser tail + tri_shape.rs split); source files 459 → 471 (+12 from the tri_shape/ split + precombined.rs + `sfmaterial` CDB crate + scattered ECS / asset / render additions); workspace members 19 → 20 (+1, Starfield CDB crate `byroredux-sfmaterial` at `crates/sfmaterial`); open issue directories 1119 → 1169 (+50 from `/audit-publish`'s legacy-compat batch — all 13 NEW closed by session end). **Bench-of-record stays at Prospector 122.7 FPS / 8.15 ms `b5726a18` (2026-05-17) but is now 57 commits stale — past the 30-commit freshness gate. R6a-stale-11 trigger fired in Known Issues; re-run when convenient against HEAD `18cfd62f`.** Audit-batch tally for the session: 13/13 legacy-compat NEW findings closed (#1212–#1224 + #1181), plus the FO4 PreCombined Mesh trilogy (#1188, #1220, #1221, #1222), plus 11 trailing audit-finishers from earlier audits (#1164, #1166, #1175, #1176, #1177, #1178, #1183, #1187, #1189, #1190, #1199), plus #869 (NiWireframe/NiShade), #762 (Starfield CDB), #967/#968 (Oblivion). 36 commits ahead of `origin/main` at session close.

---

## Session 39 — "Chaos Theory": #1115 build_render_data refactor + concurrency audit closeout  (2026-05-17 → 2026-05-18, c265032e..48646895, 32 commits)

Session 38 closed with R6a-stale-10 staged and the AUDIT_CONCURRENCY_2026-05-17 / AUDIT_TECH_DEBT_2026-05-17 reports filed uncommitted. This session opened by carrying over five trailing audit-finishers from the Session-38 batch, ground through the eight-step `build_render_data` decomposition (#1115 / TD9-001) that the renderer-audit moratorium gate had been holding, validated the post-refactor bench against the pre-refactor baseline (R6a-stale-10 closed at `b5726a18` — all three benches within the 5% gate), then transitioned overnight into a sixteen-issue closeout of the new concurrency audit's LOW/MEDIUM tier.

- **Audit-finisher carry-over (#1126 / #1151 / #1157 / #1161 / #1162)** — five trailing fixes from the Session-38 audit-bundle batch landed before the refactor opened. `#1157` (REN-D10-NEW-10): seven shaders that `#include` shader_constants.glsl got the missing `#extension GL_GOOGLE_include_directive : require` (`0b237c80`). `#1126` (REN-D6-NEW-01) / `#1162` (REN-D10-NEW-10b) / `#1151` (TD4-302): dropped redundant `BLOOM_INTENSITY` / `VOLUME_FAR` / `DBG_*` / `THREADS_PER_CLUSTER` const-redeclarations that shadowed the include's definitions (`645d3b90`, `4d6cd407`, `6f78b1bf`). `#1161` (REN-D9-NEW-08): mask `frame_counter` to 24 bits before `u32 → f32` cast for `GpuCamera` upload to prevent silent precision loss after ~16.7M frames (`ed48920a`).

- **#1115 `build_render_data` 8-step decomposition (TD9-001)** — the 1700-LOC `byroredux/src/render.rs` monolith promoted to a `byroredux/src/render/` directory module and split into seven per-topic siblings. Step 1 promotes `render.rs` → `render/mod.rs` (`1164917d`). Steps 2-7 extract `SkyParams` assembly (`a2d078c9`), light collection (`d9c63199`), water-plane re-emission (`b6bb5c2f`), particle billboard emission (`91e3b8b6`), camera viewport+frustum (`38d885aa`), and skinned-palette pass (`9d94dd56`). Step 8 lifts the static-mesh main loop into `render/static_meshes.rs` (`b5726a18`). Each step is its own commit so a future bisect against a render regression can binary-search through the split. The decomposition matches the post-Session-34 / 35 / 36 monolith-split pattern for `vulkan/context/`, `acceleration/`, `cell_loader/`, and `streaming/`.

- **R6a-stale-10 closed (`646dfb43`, bench validation)** — post-refactor bench at `b5726a18` recovered all three companion targets within the 5% regression gate. Prospector 122.7 FPS / 8.15 ms @ 2563 entities (`-1.5%` vs `1775a7e6` baseline 124.6 / 8.03, within noise); Skyrim Whiterun 211.8 FPS / 4.72 ms @ 3210 entities (`-3.0%` vs 218.4 baseline, within gate); FO4 MedTek 68.5 FPS / 14.60 ms / brd_ms=6.96 @ 10 810 entities (`+2.1%` vs 67.1 baseline — slight improvement, `#1136` FX-mesh spawn-time tagging held its CPU win after the refactor). The bench-of-record moves to Prospector @ `b5726a18`; ROADMAP repro-command table refreshed.

- **AUDIT_CONCURRENCY_2026-05-17 closeout (16 issues + 1 sibling closure)** — the concurrency audit filed at Session-38 close (six dimensions: ECS locking, Vulkan sync, resource lifecycle, thread safety, compute-AS-fragment chains, worker threads) shipped 17 NEW issues; 16 of them closed this session. **HIGH (1)**: `#1163` SSAO OOM allocator deadlock — `match allocator.lock().expect(...).allocate(...)` held the MutexGuard into the Err arm which re-locked via `partial.destroy`; hoisted to a `let` binding so the guard drops at end-of-statement (`980d9ed3`). **MEDIUM (3)**: `#1165` mirror in `context/helpers.rs:313` (depth-image init, `cf70b2d2`); `#1167` `WorldStreamingState` `Drop` impl mirrors `shutdown` for all exit paths (closes `#1168` `--bench-frames` CI-leak sub-case as a side-effect — every non-CloseRequested exit path was detaching the streaming worker, `a036ee56`). **LOW (12)**: ScreenshotBridge / ScreenshotHandle / encode-write all recover from mutex poison via `unwrap_or_else(|e| e.into_inner())` (`#1174` / `6f034425`); listener accept-race window folded into the `active_streams` lock scope (`#1172` / `734f2219`); listener `WouldBlock` poll cadence 50 ms → 5 ms (`#1173` / `b98e6604`); `join_with_timeout` rewritten to poll `Thread::is_finished` instead of spawning a watcher thread that leaks on timeout (`#1169` / `ae001b4b`); BSA / BA2 file-mutex `extract` paths recover from poison (`#1170` / `6451eec0`); CLAUDE.md vertex layout doc-rot (`#1153`); dead `TreeObjectBounds` re-export deleted (`#1154`); `SKINNED_BLAS_FLAGS` doc no longer cites deleted `build_skinned_blas` (`#1155`); `triangle.frag` line-number anchors → grep-friendly natural-language tags (`#1158` / `a55c24ac`); TLAS missing-samples scratch amortised via `mem::take` (`#1142` / `be802592`); water pipeline dynamic-state coverage pinned by forward-compat test (`#1129` / `ecb890fd`); `SKINNED_BLAS_FLAGS` / `UPDATABLE_AS_FLAGS` bit composition pinned by unit tests (`#1144` / `a2597487`); `BlasEntry.built_flags` field added + `validate_refit_flags` runtime check covers the VUID-03667 flag-set half (`#1145` / `b2fd533f`); 4 compute shaders converted to `WORKGROUP_X` / `WORKGROUP_Y` (`#1152` / `48646895`); `PartialNifImport: Send` compile-time pin via `const _: fn() = || { assert_send::<…>() }` (`#1171` / `9b4493cf`). **Skipped (4 NEW issues + #1156)**: `#1164` (HIGH, SSAO bind-failure asymmetry — wants RAII guard, deferred for review), `#1166` (MEDIUM, bloom pre-TAA wiring vs comment — needs design call between rewire and rewrite), `#1156` (MEDIUM, 80 stale `.claude/issues/<N>/ISSUE.md` files — three workflow-option choice), `#1127` (LOW, skinned BLAS scratch shrink — audit's suggested fix is unsafe since scratch is in-flight at function return; proper fix needs to extend `shrink_blas_scratch_to_fit` peak calc to include skinned entries).

Net: tests 2257 → 2264 (+7 from concurrency audit closeout test additions — `validate_refit_flags` VUID-03667 flag-set half ×3, BLAS flag-composition pins ×2, water dynamic-state coverage ×1, ScreenshotBridge mutex poison recovery ×1), LOC non-test ~177 212 → ~178 011 (+799 from `render/` split + new tests + `Drop` impl + scratch-amortisation field), source files 452 → 459 (+7 from the seven new `render/*.rs` siblings — `render.rs` was promoted in place to `render/mod.rs`), open issue directories 1100 → 1119 (+19 from `/audit-publish`'s new issue trackers). **Bench-of-record moves to Prospector 122.7 FPS / 8.15 ms @ 2563 entities (`b5726a18`, 2026-05-17) — R6a-stale-10 closed.** 22 commits ahead of `origin/main` at session close.

---

## Session 38 — "The Verdict": FO4 compat deepening + R5 verdict + audit-bundle closeout  (2026-05-15 → 2026-05-17, 05a5ae06..c265032e, 73 commits)

This session opened with the AUDIT_FO4 sweep filed at Session 37 close,
threaded the R6a-prospector-regress diagnosis (-18.5% Prospector FPS, root
cause REN-D8-NEW-08 flipping skinned-BLAS to `FAST_TRACE`) through a
same-session bisect-and-fix, closed R5 (Papyrus quest prototype) with a
hand-translated reference script that locks the M47.0 hook shape, and then
ground through a 40-issue audit-bundle closeout sweep spanning renderer
correctness, concurrency hardening, and tech-debt.

- **FO4 compat deepening (#1073 / #1074 / #1076 / #1077 / #1147 + AUDIT\_FO4\_2026-05-15)** —
  6-dimension FO4 audit filed (`9d73478a`); per-block baseline regenerated
  after #710 / #720 / #722 / #837 / #984 (`712d994d`). #1073 (FO4-D5-002):
  `NiExtraData` dispatch arm closes FO4 FaceGen truncation (`fa341f58`).
  #1074 (FO4-D2-008): 7 missing DXGI format mappings added to
  `renderer/dds.rs` (`b863b8e1`). #1076 (FO4-D6-002): BGSM/BGEM v>2
  standalone texture slots forwarded to `ImportedMesh` (`e55a8a47`). #1077
  (FO4-D6-003 Phase 1): BGSM `pbr` / `translucency` / `model_space_normals`
  flags forwarded to `ImportedMesh` (`ff7e8aa3`); Phase 2a plumbs them into
  `GpuMaterial.material_flags` (`8300f5fa`, #1147). FO4 BGSM/BGEM
  material-path normalisation drops MedTek `tex.missing` 12 → 6
  (`91b03e6b`). 7 new FO4-D{2,3,4,5,6} issue templates filed for the
  remaining audit dimensions (`37a2dac1`).

- **R6a-prospector-regress closure (`1775a7e6`)** — 8-step bisect identified
  REN-D8-NEW-08 ("Pick off 4 TLAS / acceleration LOWs from bundle #926",
  `6059e2ab`) as the cause of the -18.5% Prospector FPS / +1.23 ms fence
  regression between Session 33 close (`220e8e1`) and Session 37
  (`c8519082`). Behavioural change: skinned BLAS BUILD+UPDATE flags flipped
  `PREFER_FAST_BUILD` → `PREFER_FAST_TRACE`. Telemetry over 500 frames
  confirmed the 1:289 BUILD:refit ratio the commit reasoned about — but the
  empirical outcome reversed: at small skinned-BVH workloads (~5K-15K
  tris/body) the FAST\_TRACE construction cost more per frame than
  FAST\_BUILD by ~+0.77 ms fence on RTX 4070 Ti. Fix: split shared
  `UPDATABLE_AS_FLAGS` into `UPDATABLE_AS_FLAGS` (TLAS, stays
  `FAST_TRACE`) + `SKINNED_BLAS_FLAGS` (skinned BLAS, reverts to
  `FAST_BUILD`). Recovers +15.8 FPS (108.8 → 124.6) on Prospector;
  Whiterun 218.4 / FO4 MedTek 67.1 within noise of pre-regress baselines.
  Safety audit report shipped at `fdc22b82`.

- **R5 verdict — go ECS-native (`05b2fafa` + 3 follow-ups)** —
  hand-translated `defaultRumbleOnActivate.psc` (50 LOC Papyrus, ships on
  hundreds of vanilla Skyrim references) to
  `crates/scripting/src/papyrus_demo/` (135 LOC production + 200 LOC tests).
  All three R5 semantic gates (latent `Utility.Wait()`, multi-state
  dispatch, cross-subsystem call) translate cleanly to ECS components +
  dt-driven systems. **Load-bearing finding**: a Papyrus event handler with
  a latent wait splits into two systems — pre-wait runs on the event,
  post-wait runs when the dt counter reaches zero. Three follow-ups extend
  the prototype: SetStage / GetStageDone via `DA10MainDoorScript.psc`
  (`bdd005f1`), RegisterForUpdate / OnUpdate substrate via
  `DLC2TTR4aPlayerScript.psc` (`8d054a9d`), cross-reference method call +
  vanilla-CustomEvent non-finding via `MG07LabyrinthianDoor` (`58fe3ce4`).
  M47.0 hook shape locked; M47.2 proceeds as a per-script transpiler
  emitting this same shape. The stack-VM-as-ECS-system fallback is parked.
  Full evaluation at `docs/r5-evaluation.md`; reference fixtures at
  `docs/r5/source/`.

- **Renderer audit closeouts (#955 / #956 / #964 / #1069 / #1070 /
  #1081–#1087 / #1100 / #1108 / #1121–#1124 / #1130 / #1131)** — TAA YCoCg
  variance clip gamma 1.25 → 1.5 (#1108 / `d9aeaea3`); SVGF
  `frames_since_creation` per-FIF array (#964 / `6f1a256d`); SVGF NEAREST
  sampler on denoised indirect binding 1 (#1085 / `5723b440`); BSGeometry
  UDEC3-packed tangents extraction (#1086 / `9c91cc1a`); volumetric froxel
  clear-to-(0,1) (#1082 / `0189b7ab`); volumetric scattering coefficient
  zeroed for interior cells (#1084 / `aaa1b9bf`); TLAS
  `built_primitive_count` tracking to prevent VUID-03708 (#1083 /
  `3910b320`); WATR `reflection_color` propagated to `WaterMaterial` +
  shader (#1069 / `8fc12b99`); `traceWaterRay` constant-colour limitation
  documented (#1070 / `51281f3d`); 6 TOP\_OF\_PIPE → NONE migrations in
  caustic + gbuffer + 5 other sites (#949 / #1100 / #1121 / `e658ed09` /
  `a49eb945`); TLAS count invariant test added (#1122 + #1123); TAA
  shared-counter rationale documented (#1124); redundant depth pre-sets
  removed + panicking `debug_assert` replaced (#955 / #956 / `5cbdaf8c`);
  stale "112-byte / 112B" references in `water.rs` updated to 128B
  (#1087 / `61691170`); bloom/composite doc corrected to hard-fail (#1081
  / `2b29c34b`); doc-comment audit findings (#1130 / #1131 / `1899d3fe`).

- **Concurrency hardening (CONC-D2 / D3 / D5 series)** — queue MutexGuard
  now held across `vkQueueSubmit` (CONC-D2-NEW-01 / `1608e6a2`);
  `AccelerationManager::destroy` drains `skinned_blas` directly (#1138 /
  CONC-D3-NEW-01 / `ec9ef7c1`); cross-submission scratch-serialize barrier
  invariant pinned (#1140 / CONC-D5-NEW-01 / `878231a8`); dead sync
  `build_skinned_blas` deleted (#1141 / CONC-D5-NEW-02 / `96cb6ab8`);
  `STATIC_BLAS_FLAGS` lifted to module constant (#1137 / CONC-D2-NEW-02 /
  `e9510554`); `refit_skinned_blas` safety docstring reworded (#1139 /
  CONC-D3-NEW-02 / `0d006263`); stale `UPDATABLE_AS_FLAGS` doc-comments
  refreshed (SAFE-D1-NEW-01 / PERF-D2-NEW-01 / `a1b1deb9`).

- **Tech-debt sweep (#1110–#1150 + 4 midnight-run batches + 2 AUDIT_TECH_DEBT reports)** —
  4 midnight-run batches landed 35 LOW/MEDIUM/INFO audit fixes
  (`2b7e8e60`, `8ab81ee7`, `913f0827`, `f3fcc298`). Symbolic-ref / helper
  migrations: 14 inline `ImageSubresourceRange` literals →
  `color_subresource_single_mip()` (#1149 / `21980090`); 8 more
  `color_subresource_single_mip()` adoptions (#1117 TD3-206 / `b86ed72d`);
  13 inline memory-barrier sites → `memory_barrier` helper (#1061 /
  `9c9e37d5`); `MAX_BONES_PER_MESH` literal math → symbolic refs (#1150 /
  `c265032e`); 4096.0 exterior-cell-unit literal → `byroredux_core::math::coord`
  (#1112 / `4358bb87`); `CommonNamedFields::from_subs` adopted in
  actor / tree / pkin / scol parsers (#1113 / `2ab32ae0`); BLOOM /
  VOLUME\_FAR / water-kind / DBG\_\* / THREADS\_PER\_CLUSTER mirrored into
  `shader_constants` (#1119 / `15ee3169`). Perf: FX-mesh substring scan
  lifted from per-frame draw loop to spawn-time marker (#1136 PERF-D3-NEW-02
  / `aee85ef6`); skin-path scratch cluster + instance-buffer dirty-gate
  (#1133 / #1134 / `4f55b2f1`); `MAX_BONES_PER_MESH` 128 → 144 to cover
  FO76 vanilla ceiling (#1135 / `835793c7`). Audit-skill path-validate
  gate installed (#1114 / `457b9914`); `audit-audio.md` migrated to
  symbol-anchor refs (#1116 / `c8519082`); 5 Band-C parse-only rationale
  notes added (#987 / `362a0737`). `AUDIT_TECH_DEBT_2026-05-16.md` filed
  mid-session (`35a68567`); `AUDIT_TECH_DEBT_2026-05-17.md` filed at
  session close (uncommitted, queues next session's batch).

- **Monolith refactor sweep continued (#1118 TD9-002 / 003 / 004 / 006)** —
  4 more `git mv` + per-topic sibling-chunk splits: `crates/bsa/src/archive.rs`
  → responsibility-keyed submodules (`ba1c7a44`); `crates/nif/src/lib.rs`
  tests lifted to sibling `tests.rs` (`1a413835`);
  `crates/plugin/src/esm/records/mod.rs` → `index.rs` + `grup_walker.rs`
  (`089ba022`); `crates/nif/src/import/walk.rs` promoted to directory
  module with lifted tests (`fc4b3f11`). These four splits + the new
  `papyrus_demo/` tree + Session-37 monolith-split test re-attachments
  account for most of the +90 source-files delta.

- **Per-game NIF compat + baselines (#988 / #990 / #991)** —
  `NiLodTriShape` arm added to both import walkers (#988 / SK-D5-NEW-09
  / `bd80acb0`); `FLAG_COMPRESSED` zlib-path unit tests for
  `read_sub_records` (#990 / SK-D6-NEW-02 / `231ea1f1`); FNV / FO3 / FO76
  / Skyrim SE per-block baselines regenerated post-#988 / #984 / #710 /
  #720 / #722 / #837 (#991 / FNV-D1-NEW-01 / `890f885c`).

- **ECS + parse hygiene (#1062 / #1063 / #1110 / #1111 / #1117 / #1120 /
  #1146)** — two dead-code blocks removed from `mg07_on_activate_system`
  (#1146 / ECS-D7-NEW-01 / `e464682b`); close-with-marker orphan TODOs
  reframed (#1110 / #1111 / `b186e635`); 4 parse-but-don't-consume gate
  markers added (#1062 / TD5-010..016 / `8dbed20f`); #1063 confirmed
  already-fixed by prior work (`20d2628a`); #1117 cluster 1 quick wins
  (TD2-201/203, TD4-209, TD8-018, TD10-003 / `a01b436c`); #1120 cluster
  (TD2-204, TD8-017/019, TD10-005 + close TD2-202 / `50ecaf99`).

Net: tests 2139 → 2257 (+118), LOC non-test ~151 085 → ~177 212 (+26 127
from the 4 monolith splits + `papyrus_demo/` + audit-issue test coverage +
Session-37 split-tree test re-attachments), source files 362 → 452 (+90),
open issue directories 1028 → 1100 (+72), 11 commits ahead of origin/main
at session close. **Bench-of-record holds at Prospector 124.6 FPS / 8.03
ms @ 2563 entities (`1775a7e6`, 2026-05-16) — R6a-stale-9 staleness
threshold tripped (34 commits past fix > 30; real Vulkan-barrier + perf
changes landed since). R6a-stale-10 opens; re-bench scheduled for Session
39.**

---

## Session 37 — "Office Space": Tech-debt sweep + ESM strings loader + NIF import fixes  (2026-05-15, 5ab6a8b8..94675f12, 25 commits)

This session closed the bulk of the tech-debt batch filed in Session 36 (`#1037–#1053`),
shipped two correctness fixes surfaced by the Skyrim and NIF audits, and repaired a
binary-test regression introduced mid-session by the dead-code sweep.

- **Magic-number sweep** (#1042) — Added 30+ `NifVersion` constants (V4\_0\_0\_0 through
  V20\_5\_0\_4), 10 `bsver` module constants (OBLIVION, FO3\_REFRACTION, FO3\_PARALLAX,
  FLAGS\_U32\_THRESHOLD, RIGID\_BODY\_FLAGS16, FO4\_CRC\_FLAGS, FO4\_ENV\_SCALE,
  FO76\_SF2\_CRCS, SF\_FORM\_ID), and BSA/BA2 version constants. Swept all bare
  `NifVersion(0x...)` hex literals out of 44 source files; replaced bsver decimal
  comparisons with named constants throughout the block parsers.

- **Code-quality fixes** (#1038, #1043, #1044, #1045, #1049, #1050, #1054, #1055,
  #1057, #1058, #1072) — `build.rs` codegen for shader↔Rust constant drift;
  `impl_ni_object!` macro + `read_array_of` combinator; Z-up→Y-up coord consolidation
  in `core::math`; `CommonNamedFields`/`read_lstring_sub`/`WIRE_SIZE`; dead-code
  batch (14 findings, `allow(dead_code)` 42→25); `scripts/test-summary.sh`; audit-skill
  path rot; `StagingPool` threading through geometry-SSBO build; hardcoded Steam path
  sweep (18 sites); MILESTONE markers on 4 parse-but-don't-consume stubs; WaterFlow doc.

- **Renderer fixes** (#957, #958, #963, #993, #1021–#1023) — `instance_custom_index`
  24-bit cap assert; `UPDATABLE_AS_FLAGS` shared constant for skinned BLAS/TLAS;
  `UNIFORM_READ` in composite subpass dep; Skyrim WTHR.DALC 6-axis ambient cube consumed
  (#993); HG `g` clamp + sun\_dir in volumetric inject; `sunAngularRadius` wired through
  `GpuCamera.sky_tint.w`.

- **ESM strings loader** (#989) — New `crates/plugin/src/esm/strings_table.rs`:
  `StringsTable` parses `.STRINGS`/`.DLSTRINGS`/`.ILSTRINGS` binary format;
  `StringTableSet` + `StringsTableGuard` RAII guard threads them into `parse_esm`
  via a thread-local. `read_lstring_or_zstring` now resolves against the active table,
  so Skyrim localized names (NPC names, book titles, cell titles) display as authored
  strings instead of `<lstring 0xNNNNNNNN>` when the caller supplies the companion files.
  6 tests.

- **NIF import fix** (#976) — `BSLightingShaderProperty` walker branch replaced an inline
  `.bgsm`/`.bgem` suffix check with `material_path_from_name`, matching the
  `BSEffectShaderProperty` sibling. Starfield `.mat` JSON material refs now reach
  `material_path` instead of being dropped. Zero inline suffix checks remain in
  `crates/nif/src/import/`. 7 tests.

- **Binary test regression** — `#1049`'s `#[cfg(test)]` gate on `SkinnedMesh::new` was
  invisible to the binary crate's test compilation. Three test files
  (`commands_tests.rs`, `bone_palette_overflow_tests.rs`, `skinning_e2e.rs`) updated
  to `new_with_global(..., Mat4::IDENTITY)`.

Net: 2134 → 2139 tests (+5), LOC non-test ~143 745 → ~151 085 (+7 340), source files 348 → 362 (+14), open issues 1009 → 1028 (+19).

---

## Session 36 — "2001: A Space Odyssey": Monolith-split sweep + post-tech-debt audit finishers  (2026-05-14, 98bbbcd..ca81c19, 35 commits)

Session 35 left the audit-bundle pipeline cleared but the repo still
carried six production files plus two test files above 2 000 LOC.
Session 34's split-sweep had only reached the largest pre-existing
monoliths; the tech-debt audit grew the list back. This session
finished the remaining tech-debt audit fixes (#1024–#1036) and then
ran a second monolith split-sweep, knocking every non-context-trio
file above 2 K LOC down to per-topic sibling files.

- **Tech-debt audit finishers (#1024–#1036, #1046–#1048)** — water-exclusion now load-bearing in TLAS-build path (#1024), water grazing-angle normal clamp (#1025), `WaterDrawCommand.instance_index` assertion (#1026), CameraUBO `skyTint` propagated to 3 lagging shaders (#1028), `traceReflection` return contract unified (#1029), descriptor pool sizes derived from layout bindings (#1030), `initialize_layouts` folded into `recreate_on_resize` (#1031), `mat.stats` filters seeded slot (#1032), WTHR `wind_speed` → cloud scroll rate (#1033), neutral exterior-lighting fallback for missing WTHR (#1034), orphan `DBG_FORCE_NORMAL_MAP` renamed to `DBG_RESERVED_20` (#1035), orphan `vUV`/`vInstanceIndex` dropped from water shaders (#1036), BLAS slack constants named + `MAX_INDIRECT_DRAWS` invariant pinned (#1048), parse-but-don't-consume gating-milestone surfacing (#1047), `descriptors.rs` Vulkan boilerplate helpers fleshed out (#1046). Plus #975 (NIF `Compressed` flag honoured in `hkPackedNiTriStripsData`).
- **Monolith split sweep — 7 files split, 9 commits.** Each split converted `foo.rs` → `foo/mod.rs` via `git mv`, then chunked the body into per-topic sibling files. Test coverage preserved at parity throughout; zero workspace failures at every commit. Largest sibling reduction was 76–84% LOC per file.
  - `crates/renderer/src/vulkan/acceleration.rs` (4 383) → 9 siblings (`29e9f45`) — `constants` / `types` / `predicates` / `blas_static` / `blas_skinned` / `tlas` / `memory` / `mod` / `tests`. Largest now 1 055 LOC.
  - `crates/nif/src/blocks/dispatch_tests.rs` (3 667) → 9 per-topic test siblings (`bd45caa`) — `shader` / `havok` / `interpolators` / `controllers` / `extra_data` / `nodes` / `effects` / `starfield` / `mod`. Followup `51007db` removed 10 orphan helpers captured during test-range extraction.
  - `crates/plugin/src/esm/cell/tests.rs` (3 329) → 9 per-topic test siblings (`9c1f723`) — `light` / `addn_stat` / `refr` / `cell` / `txst` / `merge` / `wrld` / `integration` / `mod`. Shared `wrld` helpers stay `pub(super)` so `merge.rs` can reuse them.
  - `crates/nif/src/blocks/collision.rs` (2 184) → 9 production siblings (`1fe5321`) — `collision_object` / `rigid_body` / `ragdoll` / `shape_primitive` / `shape_compound` / `shape_mesh` / `compressed_mesh` / `constraints` / `phantom_action`. Shared low-level readers (`read_havok_material`, `read_vec4`, `read_matrix3`) stay private in `mod.rs` — Rust visibility makes them reachable from every descendant sibling. Pre-existing `bhk_*_tests` files moved into the directory and dropped `#[path]` shims.
  - `crates/nif/src/anim.rs` (2 101) → 8 per-phase siblings (`fe47706`) — `coord` / `controlled_block` / `transform` / `sequence` / `keys` / `channel` / `bspline` / `entry`. Cross-sibling helpers re-exported via `pub(crate) use sibling::*;` in `mod.rs` so each sibling keeps a `use super::*;` glob.
  - `crates/nif/src/import/mesh.rs` (2 212) → 8 production siblings (`014adc8`) — `material_path` / `decode` / `bs_geometry` / `bs_tri_shape` / `ni_tri_shape` / `tangent` / `sse_recon` / `skin`. Pre-existing `mesh_*_tests.rs` siblings (seven, attached via `#[path]` shims) moved into the new directory and dropped the `mesh_` prefix.
  - `crates/renderer/src/vulkan/scene_buffer.rs` (2 334) → 5 production + 3 test siblings (`ca81c19`) — `constants` / `gpu_types` / `buffers` / `upload` / `descriptors` plus the three reflection test files. `LightHeader` / `hash_material_slice` / `build_scene_descriptor_bindings` bumped to `pub(super)` / `pub(crate)` to span the new boundaries.
- **Minor cleanups** — `d2e13f2` prefixed unused let-bindings in two NIF test files with `_` (cargo fix sweep output). `51007db` followup removed 10 orphan helper duplicates in `dispatch_tests/` that got captured during the test-range extraction.

**Still pre-split (deferred to a future session):** `crates/renderer/src/vulkan/context/draw.rs` (2 571), `crates/renderer/src/vulkan/context/mod.rs` (2 363). Both are higher-risk than the seven landed here — single huge `draw_frame` function, Vulkan-spec invariants tests can't fully catch. Better with a dedicated session and a `cargo run` smoke check between each substantive step.

Net: tests 2 109 → 2 134 (+25 from audit finishers), workspace zero failures throughout, branch +35 commits ahead of origin/main at session close. Every pre-Session-36 `file.rs:N` reference in audit docs or INVESTIGATION.md files now needs translation through the new tree — see the `session35-layout` and `session36-layout`-style memory notes (or just grep the codebase by symbol name).

---

## Session 35 — "Unfinished Business": Audit-bundle closeout + tech-debt sweep  (2026-05-12 → 2026-05-14, 6622eeb..98bbbcd, 66 commits)

Session 34 left the audit pipeline mid-cycle: a still-open bundle of renderer / safety / NIF / audio findings, the SpeedTree Phase 1 placeholder gaps, and a fresh round of AUDIT_NIF / AUDIT_SAFETY reports waiting on disposition. This session closed ~28 audit issues across the bundle, shipped Skyrim WTHR end-to-end (#539 / M33-04..07), and ran a first-pass `/audit-tech-debt` that surfaced 132 findings and filed them as 17 batched GitHub issues (#1037-#1053). Two of those batches closed in the same session; five more landed partials.

- **SpeedTree Phase 1.5 close-out** — placeholder billboard wired with MODB/BNAM-derived size (#1001/#1002), normals + winding flipped to -Z front (#1000), `bs_bound` Z-up swap fixed and Billboard ref wiring restored (#994/#995), 14000-band SPT walker follow-up (#999), synthetic byte-pinned regression fixture (#998). Visual: tree REFRs render as a single front-facing card per node.
- **Skyrim sky + atmosphere** — WTHR parser shipped (#539, all four sub-tickets M33-04..07), DALC 6-axis ambient cube plumbed through `weather_system` (#993 partial), glass classifier now requires an explicit path-keyword signal (kills the rainbow-banner false-positives on Skyrim cells), AO modulation floor added on the ambient term (fixes canyon dimness).
- **Renderer + NIF audit close-outs (#910-#992 range)** — `MESH_ID_FORMAT` flipped to R32_UINT (#992); `MAX_INSTANCES` lifted to 0x40000 in lockstep with the new encoding ceiling; RT-only draws sorted to end-of-SSBO to cap `instance_map`; adaptive serial/parallel draw-sort with 2K crossover (#934); skinned BLAS first-sight moved onto per-frame cmd (#911); `image_available` semaphore recovery on `draw_frame` error path (#910); `BSBound` + `BSXFlags` wired onto root entity at NIF load (#986); SVGF pre-dispatch over-sync documented (#962); `evict_unused_blas` safety window pinned by const_assert (#960); `NiPSys*FieldModifier` into particle simulator (#984); `bhkPoseArray` + `bhkRagdollTemplate` dispatch (#980); Oblivion CELL RCLR parser (#970); `read_pod_vec` migration completed across NIF bulk readers (#981).
- **Debug-server + cell-streaming safety** — `CommandQueue` capped at 64 in-flight (#1010), `ScreenshotBridge` state cancelled on drain-timeout (#1011), `.expect()` in `handle_client` replaced with log+return (#1008), abandoned-client cancel + shutdown side-channel + bridge owner tag (#1006/#1007/#1009), skin slot + failed-slot cache cleanup on cell unload (#1003/#1004), graceful streaming-worker shutdown with bounded join (#856), truncate non-looping despawned sounds (#858), BLAS scratch buffer shrink on swapchain resize (#1005).
- **Renderer post-Markarth fixes** — `traceWaterRay` miss fallback parameterised (#1015), global mesh vertex/index pool growth capped (#1016), `traceReflection` tMin raised 0.01 → 0.05 (#1017), weather cross-fade fog lookup derives `target_night_factor` (#1018), weather sun arc derived from `tod_hours` (#1012), composite `VOLUMETRIC_OUTPUT_CONSUMED` wired into shader + Frostbite vol.a multiply (#1013), stale "76-byte Vertex" doc comments refreshed (#1027).
- **Tech-debt audit (first run)** — `/audit-tech-debt` orchestrator ran 10 dimension agents in parallel, dropped `docs/audits/AUDIT_TECH_DEBT_2026-05-13.md` with 1 HIGH + 19 MEDIUM + 100+ LOW findings. `/audit-publish` filed 17 batched issues (#1037-#1053). Same-session closeouts: #1037 (HIGH — `MAX_FRAMES_IN_FLIGHT` duplicate eliminated), #1041 (README FPS/entity claims pointer-ized to ROADMAP + FO4 armor-mesh caveat). Partials: #1038 (15 shader↔Rust drift-detection tests modelled on `caustic.rs`'s `composite_frag_caustic_fixed_scale_matches_rust_const`); #1039 (CLAUDE.md numerical claims collapsed to ROADMAP pointers, Vertex / shader list / `Next:` milestones refreshed); #1040 (audit-skill anchor rot: R16_UINT → R32_UINT, `scene_buffer.rs:~975` → `::MaterialBuffer::upload_materials`, `tri_shape.rs:695` → `::BSTriShape` packed-vertex loop, `cell.rs:211` → post-Session-34 `cell/walkers.rs`, shader filename typos `volumetric_*/bloom_*/effect_lit` fixed); #1042 (`STRING_TABLE_THRESHOLD` + `pub mod bsver` added to `version.rs`, 32 hex literals migrated across 13 files); #1043 (NIF `KeyParse` trait collapses 4 hand-rolled per-key bodies into one generic `KeyGroup<K: KeyParse>` — addresses divergent-fix history of #230 / #408 / #8353092).

Net: tests 1979 → 2109 (+130), LOC (non-test) ~164k → ~172k (+8k), source files 364 → 370, audit issues opened 17 (#1037-#1053), audit issues closed 2 fully (#1037, #1041) + 5 partials (#1038, #1039, #1040, #1042, #1043), bench-of-record `220e8e1` now 101 commits stale (was 34 at Session 34 close).

---

## Session 34 — "Titanic": Audit-bundle closeouts + M38 water ship + large-module refactor sweep  (2026-05-10 → 2026-05-12, cc025ca..0d437d6, 78 commits)

Long-running multi-day window that closed ~45 standing audit issues (Renderer-D / NIF-D / Audio dimensions), shipped M38 water rendering end-to-end, accumulated the debug-CLI surface (cam.where/pos/tp, prid, inspect, light.dump), and ended with a deliberate 10-commit code-reorganization pass that split most of the largest production-code files (>2000 lines) into focused submodules without touching behaviour. The refactor wave was an explicit user-driven request after the audit work had accumulated enough scaffolding to warrant a slim-down.

- **M38 water rendering ship (1 commit)** — `2ee1c68` lights up the full water pipeline: ECS `WaterPlane` / `WaterVolume` / `SubmersionState` components, dedicated `WaterPipeline` (vertex displacement + Fresnel), RT reflection/refraction rays against the TLAS, exterior cell loader detects water-plane refs and spawns geometry, camera submersion state writes through the new `submersion_system`.
- **Oblivion D3 audit closeouts (2 commits)** — `ac69ae5` (#965 OBL-D3-NEW-01) decodes WRLD `parent_form_id` / bounds / map fields so DLC interior worldspaces with masters resolve correctly; `382689a` (#966 OBL-D3-NEW-02) wires BSGN / CLOT / APPA / SGST / SLGM dispatch.
- **Renderer-D audit closeouts (~13 commits)** — sweep across REN-D1/D4/D5/D7/D8/D9/D10/D12/D13: #908 (recreate `in_flight` fences SIGNALED after resize), #913 (reset frame_counter on resize), #917 (gate SVGF/TAA history advance on submit), #909 / #961 (fold UBO host barriers into bulk barrier), #906 (`render_finished` per-frame-in-flight not per-image), #947 (symmetric EARLY+LATE fragment-tests dep), #914 (debug_assert TLAS bookkeeping), #915 (mirror `evict_unused_blas` call), #921 (bone palette device-local + staging copy), #916 (account 4 rays per IOR glass fragment), #922 (tighten caustic-source gate to real refractive surfaces), #912 (elide initial `cmd_set_cull_mode(BACK)`), #918 (`const_assert MAX_FRAMES_IN_FLIGHT >= 2`), #927 (release allocator Arc clones in GpuBuffer/Texture destroy), #907 (pin BUILD-time vertex/index counts on BlasEntry).
- **NIF-D audit closeouts (~10 commits)** — #936 (`NiBSplineComp{Float,Point3}Interpolator` dispatch), #937 (`Fallout3.bsver()` = 34 not 21), #938 (delete unused feature-flag predicates), #939 (per-block-type drift histogram), #940 (importer `file_name` for Tile/Sky/Water/TallGrass shaders), #941 (`BSTreadTransfInterpolator` dispatch), #942 (`BSDistantObjectInstancedNode` + `BSDistantObjectLargeRefExtraData`), #943 (V20_0_0_4 routing doc), #944 (Use Internal cond-gate pin), #728 (`BSCollisionQueryProxyExtraData` + `NiPSysRotDampeningCtlr`), #724 (header endian gate doctrine).
- **Audio audit closeouts (3 commits)** — #850 (SoundCache `clear()` + `bytes_estimate()` telemetry), #853 (drop `play_oneshot` on inactive AudioWorld), #855 (join debug-server listener on shutdown).
- **Debug-CLI surface expansion (5 commits)** — `cam.where` / `cam.pos` / `cam.tp` (`8c87468`), `prid <id>` + `SelectedRef` resource (`0000c0b`), `inspect [<id>]` per-entity component dump (`c18466e`), `light.dump` console command (`4edb3ad`), surface docs (`478b9c0`).
- **Sun + sky + glass fidelity (3 commits)** — `61e3715` (#802) sun-arc south tilt is +0.15 not -0.15 (NH-latitude games); `a7917e4` restores aerial-perspective fog + tightens sun glow; `d7604f0` glass IOR refraction shimmer on fallback-textured hits.
- **KfmCatalog (1 commit)** — `655f4d2` (#532 FNV-ANIM-4) name- and id-keyed sequence lookup so cell loader can resolve KF references.
- **Misc fixes** — #971 (XMSP MSWP material-swap overlay), #925 (window-portal sky from TOD/weather palette), #896 DROP (release ItemInstancePool slots on cell unload), #763 SF-D6-04 (`--sf-smoke <CELL>` Starfield ESM resolve-rate smoke), #865 (consume XCLL `fog_clip` / `fog_power` in composite), #890 Stage 2a (plumb BSEffect flag bits + wire `effect_lit` shader), #953 (document `images_in_flight` invariant), #950 SAFE-25 (cargo-test reflection for triangle pipeline DSLs), #579 SAFE-20 (annotate unsafe blocks), 5 LOWs from bundle #926.
- **R6a bench-of-record refresh (1 commit)** — `8d13f4d` refreshed the three steady-state interior benches at `220e8e1` (Prospector 133.5 FPS, Whiterun 217.3 FPS, MedTek 68.5 FPS); closes R6a-stale-7.
- **Audit reports filed (2 commits)** — `5d6052f` adds Renderer Dim 8 + Dim 9 + Safety audit reports; `0b8cbfc` adds NIF + performance audit findings under `docs/audits/`.
- **Code-reorganization sweep (10 commits, this conversation's drive)** — explicit user-driven slim-down of the >2000-line production files. Pattern: pull `mod tests { ... }` blocks into sibling `_tests.rs` files; split semantic seams into submodules. Skipped the 4 Vulkan files (RenderDoc-verify-only per memory) and the 2 pure-test files.
  - `2bdbc36` `byroredux/src/systems.rs` (3810) → 9 submodules under `systems/`. DRY refactors: `ensure_subtree_cache`, `write_root_motion`, `apply_bool_channels` helpers; `write_lazy!` macro collapsing 5 color-target match arms; `sample_wthr_colors` factoring 14 lerp3 calls in the cross-fade path.
  - `3b1da52` + `1c0b98d` `cell_loader.rs` (2992) → 7 submodules under `cell_loader/`. First commit moved the 18 existing flat `cell_loader_*.rs` files (load_order, refr, terrain, water, nif_import_registry, 13 tests) into the new subdir; second extracted the production body (load, unload, exterior, references, spawn, partial, euler).
  - `fa309d8` `records/misc.rs` (2714) → 7 themed submodules under `misc/` (water, character, world, ai, magic, effects, equipment).
  - `393545f` `import/mod.rs` (2534) → 372 lines (types/tests extracted to `import/types.rs` 685 + `import/tests.rs` 1508).
  - `925d507` extracted test blocks from `scene.rs` (2526) and `collision.rs` (2502) into sibling files.
  - `cff6b95` extracted test blocks from 5 more files: `render.rs` (2506), `records/mod.rs` (2449), `audio/lib.rs` (2308), `interpolator.rs` (2158), `world.rs` (1978).
  - `f04e4c1` `scene.rs` post-test-extract (2169) → 568 lines (`scene/nif_loader.rs` 1024 + `scene/world_setup.rs` 653).
  - `0d437d6` extracted types/tests from 5 more files: `anim.rs` (2208) → 2023 + `anim/types.rs` 199 + moved `anim_tests.rs` → `anim/tests.rs`; `extra_data.rs` (1931) → 1418; `properties.rs` (1722) → 867; `texture_registry.rs` (1931) → 1354; `commands.rs` (1722) → 1339.

Net: tests **1879 → 1979 (+100)**, Rust LOC (non-test) **~153 802 → 164 180 (+~10 378)**, total LOC **~160 086 → 170 688 (+~10 602)**, source files **307 → 364 (+57)** — most file growth is from the refactor sweep creating sibling tests/types files. Workspace members unchanged at 19. Open issue dirs **898 → 928 (+30)** (new NIF + Renderer + Audio audit issues filed). Largest single production file dropped from 3810 (systems.rs) to ~1500 (animation.rs, mostly tests; production code ~800). Bench-of-record `220e8e1` is now **34 commits stale** (over the 30-commit threshold) — refactor commits are pure code motion (no perf-relevant changes) and pre-refactor commits are mostly bug fixes, so drift this round is procedural. Filed as **R6a-stale-8** Known-Issues line. No new bench claims this session.

---

## Session 33 — "Into the Woods": Markarth renders: Tier 8 ship (M55/M58/M-LIGHT v1) + SpeedTree Phase 1 + perf audit-bundle close + NIF `until=` doctrine flip + Anniversary Edition path-strip  (2026-05-08 → 2026-05-10, 33f48b5..e2409c0)

21-commit multi-day session that converged three structural threads and one live-test catch. The **Tier 8 visual fidelity** stretch lit up an entire indirect-lighting pipeline in one commit — M55 volumetrics (froxel inject + integrate, single-shadow-ray RT against TLAS), M58 bloom pyramid (5-mip down + 4-mip up, R11G11B10F), M-LIGHT v1 stochastic single-tap soft shadows (angular cone), and a golden-frame regression harness pinned to the cube demo. The **SpeedTree Phase 1** arc dissected the FNV/FO3/Oblivion `.spt` TLV format from scratch (single-file dissector → tag dictionary recovery → TLV walker hitting the ≥95% acceptance gate → importer placeholder fallback → cell-loader extension switch → `--tree` CLI surface + smoke test) so foliage at least renders a placeholder card instead of crashing the importer. The **performance + NIF audit-bundle** thread closed 5 perf findings (#928–#932) and ran a fresh NIF audit that surfaced the load-bearing **`until=X` semantic doctrine flip** (#935) — niftools/nifly are inclusive (`<=`), the post-#765/#769 sweep had chosen exclusive (`<`), and every shipping `until=` gate sat at versions older than 20.0.0.5 so the bug was silent on Bethesda content but bit pre-Bethesda Gamebryo / NetImmerse legacy. The closing arc was a **live Markarth render** that surfaced an Anniversary Edition compat bug — `tex.missing` reported juniper / reach branches / driftwood all authored with the full pipeline-internal prefix `skyrimhd\build\pc\data\textures\…` that the real Skyrim runtime strips at lookup time — and the path-normalize fix that ended with the user looking up at a real reach-tree silhouette against the Markarth sky.

- **Tier 8 visual fidelity ship (3 commits)** — `33f48b5` (M55 volumetrics + M58 bloom + M-LIGHT v1 + golden frame harness) lights up the full indirect-lighting / glow / soft-shadow pipeline in one batch. M55 volumetrics adds a 160×90×128 froxel grid with two compute passes (inject + integrate), a single shadow ray per froxel against the TLAS, and HG phase scattering; sized 2× 14 MiB / slot. M58 bloom adds a 5-mip down + 4-mip up pyramid in B10G11R11_UFLOAT with a 4-tap bilinear box filter; intensity tuned to 0.15 (initially 0.20 — too high on Prospector saloon). M-LIGHT v1 ships stochastic single-tap soft-shadow with `sunAngularRadius` bumped 0.0047 → 0.020. The golden-frame harness at `byroredux/tests/golden_frames.rs` captures the cube demo at frame 60 against a checked-in PNG; opts into `--ignored` so a missing Vulkan device doesn't fail CI. `f62d4bd` glass improvements — single-sided override, fresnel rim, diffuse mip-bias at the fresnel-fallback path (the saved feedback memory "chrome → missing textures" caught this one cleanly). `b536299` (#905) bloom + volumetric image-view rebind on composite resize — without it, the new pipelines were holding stale views after window resize and the composite shader sampled garbage.
- **SpeedTree Phase 1 unblock (9 commits)** — `92f4045` regression-locks the Phase 0 closures (#611 / #615 / #872) before any forward motion. `bba63cc` adds a dedicated TREE record parser to `crates/plugin` — pre-fix every `.spt`-referencing TREE silently fell into the generic record path and lost its texture/billboard data. `8b77cb7` recon harness + corpus baseline for the format. `23abd4b` single-file dissector + TLV format crack — `.spt` is a tag-length-value chunk format with a (verified) ≈40 known tags. `6f83b1c` analyzers — full tag dictionary recovered against the corpus. `5e2f54d` TLV walker hit the **≥95% acceptance gate** against the FNV/FO3/Oblivion `.spt` corpus. `10e716a` importer ships a placeholder billboard fallback so even un-decoded trees render as a card (better than a parse panic). `674aa91` cell-loader extension switch — `.spt` references now route to the SpeedTree importer instead of NIF. `af6ad36` `--tree` CLI flag for direct visualisation + smoke test.
- **Renderer audits dim 11 + dim 16 filed (1 commit)** — `732487a` ships two new audit reports under `docs/audits/` (TAA-deep + bloom-pyramid-deep, the inputs to the perf bundle below).
- **Performance audit-bundle close (5 commits, 5 issues)** — `a5a5b6a` (#928 PERF-GP-01) gates volumetrics dispatch behind `VOLUMETRIC_OUTPUT_CONSUMED: bool = false` so the integrate pass doesn't run unless composite actually reads its output; lockstep contract documented across `volumetrics.rs` ↔ `composite.frag`. `97cae8a` (#929 PERF-CPU-01) wraps the M41 dropout-detection scaffold in `cfg!(debug_assertions)` so release builds stop paying the per-frame allocation. `04316f7` (#930 PERF-GP-02) collapses `pipeline_two_sided` and drops `two_sided` from the blend cache key — pipeline duplicates were redundant once `VK_DYNAMIC_STATE_CULL_MODE` came online; `DrawBatch.two_sided` field added as the merge-key-relevant info that was previously implicit on `PipelineKey`. `efe4c34` (#932 PERF-CPU-02) promotes `footstep_system`'s scratch Vec to a `FootstepScratch` Resource (`Vec::with_capacity(32)`, `mem::take` + restore pattern preserving capacity across frames). `ffbd3f1` (#931 PERF-GP-03) drops 9 redundant pre-barriers in `BloomPipeline::dispatch` (19 → 10 barriers/frame, 47% cut) — each `BloomFrame` slot owns its own mip allocations so cross-frame WAR is gated by the per-frame fence; rejected the audit's "~3 barriers" target as unachievable without single-pass FidelityFX SPD (several-hundred-LOC shader rewrite). Two perf findings deferred: #933 volumetric integrate early-out (subordinate to #928), #934 par_sort vs serial benchmark (needs criterion harness).
- **NIF audit + publish (1 audit doc + 10 issues filed)** — `/audit-nif` ran across 6 dimensions, surfaced 14 NEW findings (2 HIGH, 6 MEDIUM, 6 LOW) + 4 VERIFIED regression guards. `docs/audits/AUDIT_NIF_2026-05-10.md` is the report. `/audit-publish` filed 10 issues: #935 (until= semantic), #936 (BSplineComp Float/Point3 dispatch), #937 (`Fallout3.bsver()` returns 21 not 34), #938 (feature-flag predicate hygiene), #939 (drift-detector telemetry gap), #940 (importer drops Tile/Sky/Water/TallGrass `file_name`), #941 (BSTreadTransfInterpolator), #942 (FO76 InstancedNode + SSE LargeRef), #943 (`version.rs` test/dev-FO3 hygiene), #944 (NiSourceTexture cond-gate regression test). NIF-D5-NEW-04 / NIF-D5-NEW-05 bundled into the existing #728 / #329 threads.
- **NIF `until=X` doctrine flip (1 commit, #935, ~14 sites across 11 files)** — `fa6b0bd` flips every `// see #765 sweep` / `// exclusive` call site from `version < NifVersion(0xN)` to `version <= NifVersion(0xN)`. niftools' own `verexpr` token table defines `#NI_BS_LTE_FO3#` with operator `#LTE#` and the description "All NI + BS *until* Fallout 3" — `until` is colloquial for inclusive `<=`; nifly mirrors this in C++ with `<= V10_0_1_X` consistently. Pre-fix, on v=10.0.1.3 exactly `NiSourceTexture::Use Internal` was skipped (1 byte under-read); on v=10.4.0.1 exactly TexDesc PS2 L/K was skipped (4 bytes under-read). Bethesda content unaffected (every gate is older than 20.0.0.5), but pre-Bethesda Gamebryo / NetImmerse legacy (Civ4 Colonial Fleet, IndustryGiant 2, Morrowind-era mods, v10.0.1.2 BSStreamHeader files) now reads boundary fields correctly. Doctrine documented at the top of `version.rs` so future contributors don't re-flip. Boundary-regression tests rewritten under the new doctrine in `properties.rs`, `interpolator.rs`, `texture.rs`. Bundles NIF-D1-NEW-01 (NiStencilProperty siblings) + NIF-D1-NEW-02 (`target_color` since-gate on NiLightColorController / NiMaterialColorController).
- **BLAS eviction static/total split (1 commit, #920)** — `52d5a7f` adds `static_blas_bytes` as the eviction-eligible subset of `total_blas_bytes`. Pre-fix `evict_unused_blas` and the mid-batch eviction predicate compared `total_blas_bytes` (static + skinned) against `blas_budget_bytes`, but the eviction loop only walks `blas_entries` (static slots) — so on post-M41 NPC-heavy scenes skinned BLAS could push `total_blas_bytes` permanently over budget and LRU-thrash static BLAS every frame. Static add / drop / evict sites bump both counters in lockstep; skinned add / drop sites bump only `total_blas_bytes`. Regression test pins the input contract: 70% static + skinned overflow → no eviction; 90% static → eviction fires.
- **Markarth Anniversary Edition compat (1 commit, no issue — live-test catch)** — `e2409c0` adds `strip_build_prefix` helper to [`byroredux/src/asset_provider/archive.rs`](byroredux/src/asset_provider/archive.rs) and applies it at the entry of `resolve_texture_with_clamp`. Some shipping Bethesda content — most notably the Skyrim AE "Skyrim HD" trees, plants, and landscape clutter — embeds texture paths with the full pipeline-internal prefix `skyrimhd\build\pc\data\textures\…` that the real Bethesda runtime strips against a `Data\` root. Discovered live via `byro-dbg` `tex.missing` on a Markarth grid (0,0) radius 2 render — pre-fix reported 10 unique missing textures × 157 instances (24× florajuniper, 22× tundradriftwoodbranches, 22× reachtreebranch, etc.); post-fix dropped to 1 unique (`<no path, no material>` × 65, which is REFRs with no path at all — not a resolution miss). Textures registered in the registry went 361 → 370. The visual delta: foliage stopped rendering as checker billboards and showed up as real reach-tree silhouettes against the Markarth sky. Strip is generic ("last `\data\` (case-insensitive) wins") so future CC packs with different build prefixes work too. 7 unit tests cover the headline case, case-insensitive token, both separator styles, last-boundary rule, no-`\data\` passthrough, and trailing-`\data\` edge.

Net: tests **1827 → 1879 (+52)**, Rust LOC (non-test) **~147 575 → ~153 802 (+~6 227)**, total LOC **~153 335 → ~160 086 (+~6 751)**, source files **290 → 307 (+17)**, workspace members **18 → 19** (new `byroredux-spt` crate for SpeedTree), open issue dirs **858 → 898 (+40)**. ~8 GitHub issues closed (#905, #920, #928, #929, #930, #931, #932, #935). Three new audit reports filed (`AUDIT_RENDERER_2026-05-07.md`, `AUDIT_RENDERER_2026-05-07_DIM15.md`, `AUDIT_RENDERER_2026-05-08_DIM11.md` were already from session 32; this session added the **2026-05-07 dim 11 + 16** pair, `AUDIT_PERFORMANCE_2026-05-10.md`, `AUDIT_NIF_2026-05-10.md`, plus the renderer dim-12 audit that surfaced #920). New CLI surface: `--tree` for direct `.spt` visualisation. Bench-of-record `6a6950a` now **455 commits stale** (was 433 at session-32 close, +22); rapid drift continues to be a Known Issue (R6a-stale-7). Visual demo of the session: a real reach-tree silhouette over Markarth at 45.6 wall_fps / 21.91 ms / 12 725 entities / 6 833 draws — first time foliage has rendered as foliage in a Skyrim cell.

---

## Session 32 — "Smoke Signals": Audit-driven sweep: FNV-D5 + Renderer-D11 closeouts, M41-EQUIP Phase 2 close-out, smoke-test framework  (2026-05-08, cfc89af..0af2aa9)

13-commit single-day session, audit-driven. Three structural arcs converged: an **FNV-D5 dimension-5 audit** ran at HEAD `318fcaf`, surfaced 3 findings (#900 / #901 / #902), all closed within the same session — the load-bearing one (#900) was a `skin_compute` descriptor-pool exhaustion under the new M41-EQUIP entity volume that turned RT shadows off on overflowing NPCs and dumped 58 WARN / 300 frames of retry-spam. A **Renderer-D11 deep TAA audit** found 2 LOW shader-only defects (#903 NaN-propagation reliance on undefined GLSL `min`/`max`, #904 full-u16 mesh_id disocclusion compare) and shipped the fix to TAA + the SVGF temporal sibling in one batch. **M41-EQUIP Phase 2 close-out** finally got the LVLI dispatch the prebaked path needed (vanilla Skyrim+ outfits reference leveled lists, not direct ARMO refs — pre-fix Whiterun NPCs silently spawned with no gear) plus the new `--bench-hold` infrastructure, the `Inventory` / `EquipmentSlots` debug-server registration, and a runnable smoke-test harness with hard / soft pass-fail assertions. Plus four standing-queue closures: #337 NiStencilProperty capture, #720 BSEyeCenterExtraData FO4/FO76 dispatch, #873 BSGeometry per-element push-loops, #848 footstep_system stage-ordering, #891 NiTextureEffect Phase 1 import.

- **FNV-D5 audit closeouts (3 issues, audit doc `AUDIT_FNV_2026-05-08.md`)** — `4b1f56d` (#900) bumps `SKIN_MAX_SLOTS` 32 → 64 + adds `failed_skin_slots: HashSet<EntityId>` retry-suppression cleared on any LRU eviction. The pre-fix pool-sizing comment claimed `max_slots == 32 (matches MAX_TOTAL_BONES / MAX_BONES_PER_MESH)` — math was wrong (real ratio = 32768/128 = 256), comment rewritten honestly. `53f4f64` (#901 + #902) refreshes ROADMAP's `62 219` FNV ESM count to `73 054 structured + 5 625 long-tail` (post-#808/#809/#810 dispatch closeout) and rewrites R6a-stale-7's gating clause: M41-EQUIP B.2 landed, the deferral is falsified, refresh is overdue with HEAD-captured numbers (entities 2562 / FPS 143.7) inline.
- **Renderer-D11 deep TAA audit closeouts (2 issues, audit doc `AUDIT_RENDERER_2026-05-08_DIM11.md`)** — `48b106f` (#903 + #904) ships shader-only fixes to both `taa.comp` AND `svgf_temporal.comp`. NaN/Inf history guards stop relying on undefined GLSL `min`/`max` semantics for implicit NaN filtering (TAA pre-clamp, SVGF rejects-tap on detect). 15-bit mesh_id mask on disocclusion compares so bit-15 (`ALPHA_BLEND_NO_HISTORY`) toggles don't force a one-frame history reset on opacity transitions. SPV regenerated; no Vulkan-state changes (safe under `feedback_speculative_vulkan_fixes.md`).
- **M41-EQUIP Phase 2 close-out (4 commits)** — `be4663b` lights up `byroredux_plugin::equip::expand_leveled_form_id` — recursive resolver that flattens LVLI references (`OTFT.items` + `npc.inventory` CNTO entries) into base ARMO/WEAP form IDs gated on `actor_level`. Single-pick (highest-level eligible) is the Bethesda flag-bit-0-unset default; multi-pick lands all eligible (over-equips slightly, safer for render-audit workflows). 8 new tests cover passthrough, level gating, multi-pick, nested recursion, circular cap, unknown id. Both spawn paths route through it. `73adffb` adds `--bench-hold` CLI flag — keeps the engine open after the `bench:` summary so `byro-dbg` can attach against the loaded scene; closes the FNV-D5 audit's "couldn't capture `tex.missing` live" coverage gap. `9b957bb` ships `docs/smoke-tests/m41-equip.sh` + the README pattern doc + `Inventory` / `EquipmentSlots` / `ItemStack` / `InventoryIndex` / `ItemInstanceId` `inspect`-feature serde derives + debug-server registration for the equip components.
- **Smoke-test self-debugged from first run** — the user ran `m41-equip.sh` against FO4 MedTekResearch01 and the output surfaced three real bugs in the script itself: `find Inventory` was wrong syntax (correct is `entities <Component>`), `cleanup_done` was unbound under `set -u` because bash tears local variables down before `RETURN` traps fire, and the FO4 archive list omitted `Textures3-9.ba2` + `MeshesExtra.ba2` + `Materials.ba2` (pre-fix `tex.missing` reported 47 unique misses including 213× `officeboxpapers01_d.dds` and 46× `metallocker01.bgsm`). All three closed in `085321d`. `3422884` adds hard / soft pass-fail assertions parsing the bench `entities=N` / `draws=N` line + `byro-dbg`'s `(N entities)` summary lines + `tex.missing`'s `N unique missing textures` JSON header. Hard floors per cell (FO4 5000 entities / 4000 draws; Skyrim 1200 / 700) absorb half the observed values; soft thresholds warn but don't fail. The 10 809-entity FO4 load at 57.9 FPS / 17.27 ms is itself a healthy positive signal — M41-EQUIP + LVLI dispatch is producing real geometry.
- **Standing-queue closures (5 issues)** — `318fcaf` (#337 D4-NEW-01) `MaterialInfo.stencil_state: Option<StencilState>` captures all 7 non-`draw_mode` fields of `NiStencilProperty` so the silent drop at the importer boundary is closed; renderer-side stencil pipeline variants stay deferred behind two real dependencies (depth-format flip, per-MaterialKind variants) per the speculative-vulkan-fix policy. `9173920` (#720 NIF-D5-04) dispatches `BSEyeCenterExtraData` on FO4/FO76 — 625 vanilla instances no longer fall into NiUnknown; mirrors #710's `BSPositionData` sibling pattern exactly with happy-path + hostile-count regression tests. `860b122` (#873 NIF-PERF-09) collapses 5 `BSGeometryMeshData::parse` per-element push-loops to single `read_pod_vec` calls (`colors`, `normals_raw`, `tangents_raw`, `meshlets`, `cull_data`); `Meshlet` + `CullData` gain `#[repr(C)] + Default`, `read_pod_vec` widens to `pub(crate)`, new `read_u8_quad_array` wrapper for RGBA. `058fea6` (#848 AUD-D6-NEW-07) moves `footstep_system` from `Stage::Update` (parallel, pre-propagation) to `Stage::PostUpdate` (exclusive, post-propagation) — the pre-fix "~3 cm of motion" rationale underestimated fly-cam boost by ~100×. `0af2aa9` (#891 LC-D2-NEW-01) Phase 1 — new `ImportedTextureEffect` + `walk_node_texture_effects` + `import_nif_texture_effects` mirror the `ImportedLight` shape so vanilla Oblivion sun gobos / FO3 / FNV light cookies / magic-FX env maps no longer parse-and-silently-discard at the importer boundary; renderer Phase 2 stays deferred.

Net: tests **1811 → 1827 (+16)**, Rust LOC (non-test) **~146 399 → 147 575 (+~1 176)**, total LOC **~152 159 → 153 335 (+~1 176)**, source files **289 → 290 (+1)**, workspace members **18** (unchanged), open issue dirs **853 → 858 (+5)**. ~9 GitHub issues closed (#337, #720, #848, #873, #891, #900, #901, #902, #903, #904). Two new audit reports filed (`AUDIT_FNV_2026-05-08.md`, `AUDIT_RENDERER_2026-05-08_DIM11.md`). New CLI surface: `--bench-hold` + `--materials-ba2` (the latter pre-existed but was newly surfaced in CLAUDE.md). New observability surface: `docs/smoke-tests/` with the M41-equip script as the first runnable smoke. Bench-of-record `6a6950a` now **433 commits stale** (was 419 at session-31 close, +14); the R6a-stale-7 row's narrative was rewritten in #902 to drop the falsified-deferral framing.

---

## Session 31 — "The Fast and the Furious": Cell-load perf bundle, M41-EQUIP scaffold, REFR rotation fix, audit-bundle closeout  (2026-05-06 → 2026-05-08, 086b25c..470f737)

55-commit session spanning two-and-a-half calendar days. Three structural arcs converged: the 2026-05-06 cell-load performance audit (dims 7 + 9) drove a coordinated batch that turned per-REFR / per-NPC / per-frame O(N²) and O(N) hot paths into deduped / batched / dirty-gated O(1)s — REFR placement dedup (#879), NPC spawn cache (#880), batched DDS uploads (#881), batched StringPool lock (#882), unload_cell single fan-out (#883), dirty-gated material SSBO (#878), and `tracing` spans across the whole chain (#886) so the next regression is observable instead of inferred. M41-EQUIP shipped a five-phase scaffold (#896 Phases A.0 → B.2) that introduced `Inventory` + `EquipmentSlots` components, the `ItemInstancePool` resource, and per-game ARMO → worn-mesh resolution for both kf-era and Skyrim+ paths — NPCs now spawn wearing their default outfit. A long-running REFR rendering bug pinned to wrong Euler→Y-up rotation composition order (`Rx · Ry · Rz`, not `Rz · Ry · Rx`, after the diagnostic CLI flag landed in `196dd67`). On top: REN-D15 audit closed out, the NIF parser perf cluster (#834, #872, #874-#876) rolled `Vec<String>` → `Vec<Arc<str>>` + `read_pod_vec` extension into 5 sites, and the M44 audio crate's "API ships, cell loader doesn't call it" reverb-send caveat from Session 30 finally got wired (#846).

- **Cell-load perf bundle (2026-05-06 audit dims 7 + 9, 7 commits)** — `d5f0862` (#879) refcount-dedups REFR placements that share a cached NIF; `2081338` (#880) routes NPC spawn through the process-lifetime scene-import cache so Megaton's 31 dwellers no longer re-parse skeleton + body + head from BSA bytes per spawn; `7c6c156` (#881) batches cell-load DDS uploads into one fence-wait; `fc06921` (#882) batches the StringPool write-lock per `spawn_placed_instances` call (was per-mesh, churning the lock); `a79dfb9` (#883) collapses `unload_cell`'s six sequential SparseSet scans over the victim list into a single fan-out walk; `683bc3b` (#878) dirty-gates the per-frame material SSBO upload via content hash so byte-identical frames skip the upload; `73a7a66` (#886) wires `tracing` spans across the cell-load critical path so the next regression is locally diagnosable. Two refactors fall out: `0c3b61c` extracts `DeferredDestroyQueue<T>` shared by mesh + BLAS; `ca3cbdb` extracts `ParsedNifCache<T>` shared by both NIF cache resources.
- **M41-EQUIP scaffold (#896, 9 commits across two phases)** — `0a0d652` Phase A.0 lands `Inventory` + `EquipmentSlots` components + `ItemInstancePool` resource without wiring any spawn/render path. `f1b3156` Phase A.1 walks NPC inventory, spawns ARMO meshes, populates ECS — concurrent body+armor render kept as deliberate spike; `21ae560` Phase A.2 pre-scans for body-slot armor and skips `upperbody.nif` when present, killing the z-fight + 2×-bone-palette overhead. `121c705` Phase B.0 + `24a7bd8` Phase B.1 + `4ec9bb6` Phase B.2 build the per-game `resolve_armor_mesh` helper (Skyrim+ ARMO → ARMA → worn-mesh chain) and wire it into both spawn paths. `775412f` aligns `ItemStack.base_form_id` with the codebase's u32 form-id convention; `b9a6bc6` credits xEdit / ElminsterAU for the ESM record-shape definitions.
- **REFR rotation pinned (2 commits)** — `196dd67` ships a `--rotation-mode 0..3` CLI flag to triage every Euler→Y-up composition order in isolation; `386aabb` confirms the bug as wrong composition: REFR Z-up Euler `(rx, ry, rz)` must be `Quat::from_euler(Rx) * Quat::from_euler(Ry) * Quat::from_euler(Rz)` after the Z-up→Y-up axis remap, not the reverse the importer was using. Closes a long-running placement bug visible across exterior cell loads.
- **REN-D15 audit closeout + renderer ambient polish (3 issue commits + 4 renderer)** — `84eb74e` (#897 REN-D15-01) derives the fog `night_factor` from the climate-driven TOD slot pair so palette and fog stop disagreeing on "day vs transitioning" for ~0.3-2h windows on non-default CLMTs (FO3 Capital Wasteland's `[5.333, 10, 17, 22]` was the canonical case); `f9683ab` (#898 REN-D15-02) fixes the `triangle.frag::INTERIOR_FILL_AMBIENT_FACTOR` docstring's perceptual claim; `f92a2b4` (#899 REN-D15-03) gives WTHR ANAM/BNAM cloud layers 2/3 distinct interim scroll multipliers (`0.85×`/`-1.15×` base U) so the four-layer composite no longer collapses onto two visually identical pairs when ANAM/BNAM is absent or matches DNAM/CNAM. Around them, four renderer-side ambient tweaks: `f684a91` Kaplanyan-Hoffman specular antialiasing; `cdc3b01` half-Lambert wrap on interior-fill directional; `98d644c` isotropic ambient injection for interior-fill (replaces the per-fragment Lambert term); `977682a` metallic ambient + geometric-normal AO for corrugated metal (Nellis museum). Plus `15c1eab` (#887) gates the BSTriShape Bitangent X / Unused W slot read on `VF_TANGENTS`.
- **NIF parser perf cluster (5 commits, 3 audits' worth of NIF-PERF rows)** — `a8495b7` (#834 NIF-PERF-05) promotes `NifHeader.block_types: Vec<String>` to `Vec<Arc<str>>` + new `block_type_name_arc(i)` accessor so the four NiUnknown recovery sites refcount-clone instead of paying `Arc::from(&str)` per dispatch failure; `c1b8bfc` (#872 NIF-PERF-08) adds `HasObjectNET::name_arc()` (default `None`, override on every NiObjectNETData-backed block) so `walk.rs`'s `resolve_affected_node_names` and `resolve_block_ref_names` refcount-bump existing `Arc<str>` storage instead of allocating fresh names; `1573660` (#874 NIF-PERF-10) adds `NifStream::read_u16_triple_array` — three sites collapse `read_u16_array(N*3) + chunks_exact(3).map(...).collect()` into one `read_pod_vec::<[u16; 3]>` (BsTriShape inline path drops a dead `allocate_vec` pre-allocation along with it); `b2a7451` (#876 NIF-PERF-12 + #875 NIF-PERF-11) bulk-reads `block_type_indices` / `block_sizes` via a new `read_pod_vec_from_cursor` helper in header.rs and changes `MorphTarget.vectors` from `Vec<[f32; 3]>` to `Vec<NiPoint3>` so the bulk-read result moves in place (axis-preserving collect was a pure no-op memcpy).
- **Parser correctness + observability (8 issues)** — `c2c62e2` (#571 SK-D1-02) warns when BSDynamicTriShape produces vertices but no triangles (silent-import path now audible on broken / stripped-down mod facegen NIFs); `3b2e489` (#816 FO4-D4-NEW-04) preserves SCOL `FULL` display name (124 / 2617 vanilla SCOLs ship one) — `ScolRecord.full_name` now matches `PkinRecord::full_name`'s lstring-or-zstring routing; `4b38f49` (#889 SK-D1-NN-03) renormalises half-float skin weights at decode via a new `renormalize_skin_weights` helper shared by the inline and SSE-buffer twins (was asymmetric vs the NiSkinData path's `densify_sparse_weights`); `470f737` (#888 SK-D1-NN-02) documents `decode_sse_packed_buffer`'s SSE-only contract + adds the `VF_FULL_PRECISION` constant for the future FO4-extension branch; `2143899` (#892 LC-D2-NEW-02) adds opt-in `ParseOptions::validate_links` flag + `NifScene::link_errors` field so dangling `BlockRef`s surface in dev / `nif_stats` builds without forcing the cost on the default path. Other parser additions: `e973d0d` (#815) parses PKIN `FLTR` workshop build-mode filter; `c43e740` (#893) adds the `StringPool::intern` / `get` stack-buffer fast path (256-byte `LOWERCASE_STACK_BUF`, allocation-free for 99% of asset paths); `6307b6d` (#895 LC-D6-NEW-03) documents `StringPool::resolve`'s lowercase-canonical-form divergence vs Gamebryo's case-preserving `NiFixedString`. Diagnostics: `3956167` (#598) ships a `ba2_ratio_anomaly` scanner; `58ab3cf` (#601) extends `nif_stats` with `--all` + `--min-count` for long-tail visibility; `843aed2` (#841) extends the skin inspector with bone-world + palette dump as a triage tool for the FNV body-skinning spike artifact.
- **Audio M44 follow-on + audit polish (8 issues)** — `6794b04` (#846) wires the reverb send to interior/exterior cell type (the API shipped in M44 Phase 6, no caller had flipped it — every cell sounded the same). `88443c6` (#843 + #844 + #847) batches three audit findings: `AudioWorld.multi_listener_warned` debounce flag for multi-AudioListener scenarios; `ActiveSound.stop_issued` flag eliminates `prune_stopped_sounds`'s tick-by-tick re-stop walk during fade-out windows; `set_reverb_send_db` doc names the kira `with_send` build-time-only constraint so callers know it's a "next-dispatch knob" not a live mixer fader. `9f90a72` (#852 + #851 + #859): `pending_oneshots` becomes `VecDeque` with O(1) `pop_front` at cap (was O(n) `Vec::remove(0)` shift); `drain_pending_oneshots` moves the manager-active gate before `mem::take` (defensive — the unreachable branch could otherwise drop the queue); `SoundCache` doc names the dormant-API status. `2143899` (#849) documents `sync_listener_pose`'s listener-handle reuse contract across `AudioListener` entity churn (kira `listener_capacity = 8` matters). The R1 follow-up `84ab376` (#781) skips `to_gpu_material()` on MaterialTable dedup hits — the cached `GpuMaterial` is byte-identical so the conversion was wasted work.
- **ECS / scheduler / debug-server doc hygiene + cleanup (6 issues)** — `35da45e` (#867 + #868 + #857): `Scheduler::run` rustdoc names panic-propagation behaviour in both `parallel-scheduler` enabled / disabled builds (rayon's no-cancel-on-panic vs sequential short-circuit); same docstring spells out the structural re-entry impossibility (`Scheduler` is intentionally not a `Resource`) so a future maintainer doesn't promote it and trip `BorrowMutError`; debug-server bind hostname carries a lockstep-coupling note at both call sites. `80a27db` (#885 CELL-PERF-09) replaces `stamp_cell_root`'s per-eid push loop with `entry.extend(first..last)`. `80d5fd6` (#866 FNV-D6-NEW-07) case-folds `AnimationClipRegistry` path keys internally (was caller-normalised contract with no enforcement; foot-gun for IDLE-record / Papyrus-routed callers).
- **Closed-issue refs + cleanup (3 commits)** — `aab7dd6` (#725) import-pipeline polish (vertex_map drop, parallax defaults, Lighting30 comment); `606aca0` (#840) replaces stale closed-issue refs in NIF aggregator log strings + tightens a regression assert; `616cbac` (#812) promotes BA2 zlib size-mismatch log to warn level.
- **Audits filed** — `0392781` (perf dim 7 + 9 audit), `d9805d0` (Legacy compat dim 6 + Skyrim dim 1 + 4); `docs/audits/AUDIT_RENDERER_2026-05-07.md` + `_DIM15.md` filed mid-session driving the REN-D15 closeouts.

Net: tests **1729 → 1811 (+82)**, Rust LOC (non-test) **~140 312 → 146 399 (+~6 087)**, total LOC **~146 072 → 152 159 (+~6 087)**, source files **282 → 289 (+7)**, workspace members **18** (unchanged), open issue dirs **826 → 853 (+27)**. ~30 GitHub issues closed; M41-EQUIP scaffold open (#896 phases A + B shipped, full equip-render integration still pending). M44 audio's "cell loader doesn't call `set_reverb_send_db`" caveat from Session 30 closed by #846. Bench-of-record `6a6950a` now **419 commits stale** (was 363 at session-30 close); refresh still deferred until M41 visible-actor workload — the cell-load perf bundle is on the streaming-in critical path, not the steady-state per-frame path the bench measures, so the existing bench remains representative for now.

---

## Session 30 — "The Sound of Music": M44 audio end-to-end, cell-streaming hardening, concurrency audit closeouts  (2026-05-05 → 2026-05-06, 9ec71d2..f3c0f08)

40-commit session spanning ~24 hours. Headline arc was M44 audio shipping six phases in a single push — `byroredux-audio` is now the 18th workspace crate, with kira-backed spatial sub-tracks, BSA decode, looping per-emitter sounds, streaming music, and a global reverb send. Around it, three companion arcs converged: the cell-streaming worker grew real fault-tolerance (panic catch + cache reuse + evicted-clip release) closing the durability gap surfaced during M40; the 2026-05-04 ECS performance audit's remaining items closed out (root cache, scratch hoist, billboard cycle collapse, NIF Vec pre-size); and a fresh concurrency audit on dims 2-3 found mostly fixed-without-closure issues plus three new low-severity defensive gaps. No bench refresh — `6a6950a` now 363 commits stale, still gated on M41 visible-actor workload.

- **M44 audio (Phases 1–6, 5 commits)** — `1532392` Phase 1 scaffolds the `byroredux-audio` crate on `kira 0.10` with `AudioWorld` + ECS components (`AudioListener` / `AudioEmitter` / `OneShotSound`); `b93c76f` Phase 2 wires BSA → `StaticSoundData::from_cursor` decode through symphonia + a `SoundCache` resource; `45a9864` Phase 3 lands real spatial playback through kira's spatial sub-track model with lazy listener creation, per-emitter `SpatialTrackHandle`, prune-on-Stopped; `3987ecd` Phase 3.5 adds the `play_oneshot` queue API + `FootstepEmitter` + `footstep_system` (XZ-plane stride accumulator, vertical motion excluded), `--sounds-bsa <path>` decodes canonical FNV dirt-walk WAV; `e191d9f` Phases 4+5+6 ship looping ambient (`AudioEmitter.looping = true` applies kira's `loop_region`), streaming music (`load_streaming_sound_from_bytes/_from_file` + `play_music` / `stop_music` / `is_music_active`), and the global reverb send (per-cell `set_reverb_send_db` over a `SendTrackBuilder.with_effect(ReverbBuilder)`). `db669e3` (#842) bumps kira sub-track + send-track capacities above default. 12 default tests + 5 `#[ignore]`d real-data integrations covering BSA decode, full lifecycle, queue-driven lifecycle, looping survives natural duration, streaming play/stop on real OGG.
- **Cell-streaming hardening (M40 follow-on)** — `6622c51` (#854) wraps the streaming worker in `catch_unwind` so a NIF parser regression no longer permanently bricks exterior streaming (closes the C6-NEW-01 finding from `AUDIT_CONCURRENCY_2026-05-05.md`); `37447c9` (#862) early-skips already-cached NIFs in the worker so re-entered cells don't re-parse; `f813546` (#864) early-outs `finish_partial_import` when the cache already holds the model; `8862394` (#863) releases evicted clip handles back into `AnimationClipRegistry` so cell-streaming doesn't grow it unboundedly; `a34cb04` (#861) plumbs extended XCLL fields through `CellLightingRes`; `ffaf74a` (#860) drops dead `CellLoadResult.weather / .climate` fields; `f3dc1ee` (#801) wires SVGF / TAA recovery from cell-streaming events (paired alpha bump on disocclusion).
- **ECS performance audit closeouts (final four from 2026-05-04 perf audit)** — `0e39203` (#826 ECS-PERF-04) caches the root set in `world_bound_propagation_system` keyed on storage-len triple; `ddfcc81` (#827 ECS-PERF-05) merges duplicate `Name` queries in `animation_system` prelude; `45d99ac` (#829 ECS-PERF-07) collapses the read+write `GlobalTransform` cycle in `billboard_system`; `cec205c` (#835 NIF-PERF-04) pre-sizes `ImportedScene` collection Vecs from block count to avoid the per-block reallocation walk.
- **Concurrency audit (dims 2 + 3) + 5 closeout fixes** — Filed `docs/audits/AUDIT_CONCURRENCY_2026-05-06.md` covering Vulkan sync + resource lifecycle. Most issues already silently fixed (`#677` DEN-9 SVGF/TAA recreate barriers actually re-issued via `initialize_layouts`, `C2-01` / `C2-02` from 2026-04-12 long-since closed). Three new findings, all defensive-gap LOW: `#871` SkinSlot `output_buffer` leaked when `allocate_descriptor_sets` fails after buffer alloc succeeds — fixed in `947e5f7`. Existing-issue closeouts: `f616941` (#655 LIFE-M2) `SwapchainState::destroy` upgraded to `&mut self` + clears views vec + nulls swapchain; `8deac1e` (#675 DEN-5) SVGF sky/alpha-blend early-out writes `moments.b = 0` (never accumulate) instead of `1.0` (first-frame seed); `7ecf861` (#799 SUN-N3) sun glow halo respects `sun_intensity` ramp so it fades with the disc through dawn/dusk; `3846648` (#807 R1-N7) reserves material slot 0 for the neutral-lit `GpuMaterial::default()` so the three-way overload (default-init / first-interned / over-cap fallback) collapses to a single clean fallback meaning.
- **M41 / animation closeouts** — `9ec71d2` (#794 M41-IDLE + M41.0) pins the animation chain healthy with a 3-layer regression suite: parser diagnostic + 4 synthetic e2e + 1 real-data e2e in `crates/nif/tests/mtidle_motion_diagnostic.rs` and `byroredux/src/systems.rs::animation_system_e2e_tests`. Real FNV `mtidle.kf` → `animation_system` produces a 1.49 component-wise rotation delta on `Bip01 Spine` after 4 ticks. `2b2057a` files #841 (M41-PHASE-1BX) — body-skinning spike artifact pinned with bind-pose disagreement diagnostic + spike-cause documentation gap; `8d62ac0` adds `skin.list` / `skin.dump` debug commands as triage tools for #841. `6995a7c` (#845 AUD-D4-NEW-04) per-emitter unload fade for looping sounds.
- **Parser + renderer hardening** — `0ef36fa` (#570 SK-D3-03) widens `material_kind` to `u32` end-to-end across the variant ladder (was `u8` truncating Skyrim+ kinds 256+); `9784b43` (#376 F2-02) extracts the FNV CONT DATA flags byte from the 5-byte payload (Oblivion ships 4-byte, FNV grew a flags byte); `3852bc9` (#91 SAFE-11) validates the pipeline cache header before passing to the driver — refuses corrupt / cross-vendor caches with a clean error instead of GPU-undefined behaviour; `cda40a1` (#625 CPU side) surfaces `BSValueNode` + `BSOrderedNode` subclass fields (was previously demoting both to `NiNode`); `286e1f1` (#870) `const_assert MAX_FRAMES_IN_FLIGHT == 2` for the shared depth image so a future bump to 3 fails at compile time instead of running with under-allocated framebuffers; `bda4eed` (#690) adds disk-resident v103 BSA regression test against vanilla Oblivion archives; `45428cf` (#791) inverts the `CellRootIndex` map for O(victims) cell unload (was O(roots) per victim, the cell-stream-out hot path); `5c89b79` (#792) clarifies `stamp_cell_root` inner-loop docstring; `3ed0a4e` (#821 REN-D9-NEW-02) documents the window-portal raw-N bias asymmetry; `cd0265c` cross-references the #869 wireframe / flat-shading deferral at every site so a future contributor doesn't re-discover the same gap.
- **Diagnostics + audits** — `ef86bbd` adds a `ba2_extensions` diagnostic example as a #762 planning probe; `c75940f` fixes two stale verification claims in the audit-renderer template; `f44d460` files audio-crate safety + Skyrim SE rendering validation audit reports; `f3c0f08` adds Oblivion compatibility audits for dimensions 2 and 4.

Net: tests **1649 → 1729 (+80)**, Rust LOC (non-test) **~134 834 → ~140 312 (+~5 478)**, total LOC **~139 950 → ~146 072 (+~6 122)**, source files **276 → 282 (+6)**, workspace members **17 → 18 (+1, `byroredux-audio`)**, open issue dirs **798 → 826 (+28)**. New crate (`byroredux-audio`), new ECS components (`AudioListener` / `AudioEmitter` / `OneShotSound` / `FootstepEmitter`), 6 audit reports filed (audio safety, Skyrim SE validation, Oblivion compat dim 2/4, concurrency dim 2/3). Bench-of-record `6a6950a` now 363 commits stale (was 322 at session-29 close); refresh still deferred until M41 visible-actor workload — the M44 audio path adds no rendering-side work, so the existing bench remains representative.

---

## Session 29 — "Marathon Man": Three-day audit-bundle marathon: M-NORMALS finishers + perf/Skyrim audit closeouts  (2026-05-03 → 2026-05-05, b19cef9..c48d2dd)

54-commit grind across three calendar days, no milestone churn — Sessions 27-28 had landed the load-bearing M-NORMALS + RenderLayer architectural work; this session was the long-tail closeout. Three audit reports filed mid-session (2026-05-03 safety + compatibility multi-dim, 2026-05-04 performance + Skyrim D5) drove the bulk of the issue queue. The visual-quality arc that started in Session 26 finally settled into a stable per-vertex-tangent path; the R1 MaterialTable refactor got its missing telemetry + safety cap + per-field offset guard; the FNV ESM dispatch table closed its long-tail; the NIF parse hot path picked up rayon parallelism + four allocation-collapse fixes.

- **M-NORMALS follow-on fixes** — Session 27's tangent-space landing left several gaps that surfaced under live testing: nifly's Bethesda tangent convention import was wrong-handed (`#786 R-N2`, 5dde345); FO4+ BSTriShape ships per-vertex tangents inline in the packed-vertex blob, distinct from Skyrim's NiBinaryExtraData path (`#795` `#796`, b63ab0c — adds the inline decode); `perturbNormal` re-enabled default-on with the Path-1 transform fixed (`#786` `#787` `#788`, b8ab477).
- **Glass / IOR refraction loop** — `#789` (b38d16b) closed the glass-passthrough infinite loop on IOR refraction via a texture-equality identity check; `DBG_VIZ_GLASS_PASSTHRU = 0x80` (f54e8af) added as a permanent diagnostic bit; window-portal demote + `GLASS_RAY_BUDGET 512 → 8192` (9a4dc15); IOR refraction sky-tint fallback replaced with cell-ambient for interiors (bb53fd5); `dds_mip_scan` example (a117df5) shipped as a triage tool while bisecting. Also `#820` REN-D9-NEW-01 (36d7176) — Frisvad orthonormal basis for IOR refraction roughness spread, replacing the cross(N, world-up) construction that degenerated near vertical surfaces.
- **R1 MaterialTable closeout** — `#785 R-N1` (b19cef9) reverted a stale-hunk regression of `#776` in `ui.vert`'s MaterialBuffer read; `#797 SAFE-22` (c935775) caps `MaterialTable::intern` at MAX_MATERIALS = 4096 with a one-shot warn instead of growing unboundedly; `#780 PERF-N1` (153008a) added telemetry on the dedup ratio (Prospector 1200 placements → 87 unique materials, 14× hit rate); `#804 R1-N4` (5f6eb1d) dropped the unread `avg_albedo` field from `GpuMaterial` (272 → 260 B); `#803 STRM-N2` (2cdd4b6) persists `cloud_offset` across cell transitions instead of resetting to zero. Closeout doc-and-test sweep: `#805 R1-N5` (b78c85a, partial) refreshed stale R1 phase docs in `material.rs`; `#806 R1-N6` (c48d2dd) added `gpu_material_field_offsets_match_shader_contract` pinning all 65 named-field offsets across 16 vec4 slots — the size invariant alone could not catch a within-vec4 reorder, e.g. swapping `texture_index ↔ normal_map_index`. The #806 fix also retroactively cleaned up three "272 B" docstring references the #805 partial-fix had introduced (size has been 260 B since #804).
- **NPC spawn finishers (M41.0 long-tail)** — `#772` (3c32a5e) gates B-spline pose-fallback on a `FLT_MAX` sentinel so NPCs no longer vanish under FNV `BSPSysSimpleColorModifier` particle stacks that share keyframe time-zero with the actor's animation player; `#790` (da99d15) deduplicates `AnimationClipRegistry` by lowercased path so cell streaming doesn't grow the registry unboundedly (one full keyframe set was leaking per cell load); `#793` M41-HANDS (da8d7e2) loads `lefthand.nif` + `righthand.nif` alongside `upperbody.nif` on kf-era NPCs — every Doc Mitchell, Sunny Smiles, Megaton dweller now renders with hands.
- **FNV ESM long-tail dispatch** — three commits clear the catch-all bucket: `#808` (5101eee, PROJ + EFSH + IMOD + ARMA + BPTD), `#809` (0dcfd33, REPU + EXPL + CSTY + IDLE + IPCT + IPDS + COBJ), `#810` (7156ce5, 31 long-tail records bulk-dispatched). Plus a Skyrim climate sibling `#693` O3-N-05 (6c11893, parses XCMT music + XCCM climate refs).
- **Texture/material parser closeouts** — `#813` + `#814` (6941da6) parse FO4 TXST DODT decal-data sub-record + DNAM flags (207/382 + 382/382 vanilla TXSTs respectively were silently dropping their authoring); `#563` (40802fe) branches `BSShaderTextureSet` slot routing on `BSLightingShaderType` so SkinTint and HairTint sample from the right slots; `#530` (d9bc363) per-byte range-check on CLMT TNAM time-of-day breakpoints; `#539 M33-07` (9b20691) thread `GameKind` through `parse_wthr` so FNV's WTHR schema doesn't silently degrade into Skyrim's; `#817` FO4-D4-NEW-05 (af9f4de) exposes 5 FO4-architecture maps in the `categories()` index; `#819` FO4-D4-NEW-07 (d8f859d) adds a real-data FO4 ESM parse-rate harness; `#822` FNV-D3-DOC (ca6be24) drops stale Prospector entity counts from `cell_loader.rs` comments; `#811` FO4-D2-NEW-01 (f480337) replaces BA2 reader's cascading version `if`s with an exhaustive `match` over `{1, 2, 3, 7, 8}` — unknown majors now bail at `open()` time instead of silently falling through to v1 layout, matching the BSA reader's allowlist discipline at `archive.rs:165`.
- **Renderer / Vulkan polish** — six fixes against the audit backlog: `#573 SY-2` (ceab8b5, drop spurious BOTTOM_OF_PIPE from the main render-pass outgoing dependency); `#650 SH-5` (585ab3a, SVGF temporal adds normal-cone rejection alongside mesh_id so denoising skips disocclusion across surface-orientation boundaries); `#671 RT-8` (8dff06f, GI miss falls back to per-cell ambient instead of hardcoded sky); `#673 DEN-2` (688bafa, SSAO dispatch barrier preserves cleared AO contents across recreate); `#682 MEM-2-7` (3314ee0, shrink TLAS build scratch on hysteresis instead of holding the high-water mark forever); `#683 MEM-2-8` (a82a58a, collapse per-frame ray-budget buffers into one shared); `#678 AS-8-6` (a39158a, build_tlas missing-BLAS warning excludes !in_tlas skips so culled-far entities don't fire false-positive warnings); `#798 SUN-N1` (221f2d7) ramp directional sun by `sun_intensity` at upload, not in-shader; `#800 SUN-N4` (0a10ec1) gate sun disc on `dir.y > 0` so it doesn't paint over the sky-lower ground tint at sunrise/sunset.
- **Audit-bundle: ECS performance** — five fixes against the 2026-05-04 perf audit: `#823 ECS-PERF-01` (583d04d, gate `lock_tracker::held_others` Vec collection on `cfg(debug_assertions)` — release builds were paying ~100 small allocs/frame for a no-op); `#824 ECS-PERF-02` (a3caad7, refill `NameIndex.map` in place instead of `HashMap::new()` + swap, eliminating ~3 ms cell-stream-in spike); `#825 ECS-PERF-03` (a8ea5e1, cache root set in `transform_propagation_system` keyed on `(Transform::len, Parent::len, next_entity_id)` — saves ~250 µs/frame at Megaton scale); `#828 ECS-PERF-06` (b79c0a8, hoist `events`/`seen_labels` scratches out of `animation_system`'s per-entity loop and replace `mem::take` with `clone` so capacity persists); `#466 E-03` (7a3299d, `World::despawn` poisoned-lock panic now names the offending component via a `type_names` side-table — companion regression test added).
- **Audit-bundle: NIF parse performance** — four fixes: `#830 NIF-PERF-06` (456f6b3, parallelise `pre_parse_cell` model loop with rayon — ~6-7× expected cell-stream-latency reduction on FNV/SE exterior grids); `#831 NIF-PERF-03` (22092c0, drop 9 sites where `stream.allocate_vec::<T>(n)?;` was used as a bound-check and leaked an empty Vec; `#[must_use]` added to prevent regression); `#832 NIF-PERF-01` (b068f1b, drop per-block `to_string()` on parse-loop counters by switching `entry().or_insert()` to `get_mut`/`insert` split — ~150 KB/cell of throwaway short-string allocations on Oblivion); `#833 NIF-PERF-02` (f11bc79, collapse double-allocation in 6 NIF bulk-array readers via a new `read_pod_vec<T>` helper — ~2-5 MB/cell of redundant heap traffic on FNV interiors goes away. Includes top-of-module compile-error gate for big-endian hosts; the audit's preferred bytemuck path was rejected because bytemuck is not actually a workspace dep despite the audit's claim).
- **Audit-bundle: Skyrim D5 closeouts** — three fixes from 2026-05-04 Skyrim audit: `#836` SK-D5-NEW-02 (7b78837, gate BSTriShape `data_size` warning on `num_vertices != 0` — kills 67 false-positive WARNs/parse on SSE skinned-body reconstruction path); `#837` SK-D5-NEW-03 (44a25f0, land BSLagBoneController + BSProceduralLightningController parsers — closes ~120 by-design block_size WARN events/Meshes0 sweep); `#838` SK-D5-NEW-07 (8d416cc, **architectural**: BSLODTriShape inherits from NiTriBasedGeom not BSTriShape per nif.xml; routed through new `NiLodTriShape` wrapper — 23-byte over-read on every Skyrim tree LOD now closed, Meshes0 sweep is `100.00% clean / 0 truncated / 0 recovered` with **zero realignment WARNs**).
- **Audit reports filed** — `docs/audits/AUDIT_*_2026-05-03_*.md` (multi-dim safety + compatibility, 0ac87b1) + `AUDIT_PERFORMANCE_2026-05-04_DIM4.md` + `_DIM5.md` + `AUDIT_SKYRIM_2026-05-05_DIM5.md` + `AUDIT_FNV_2026-05-04_DIM3.md` + 3 FO4-DIM-* + RENDERER-DIM9 reports. Priority-review note (a318ab2) reorders Tier-3 audit cadence and promotes audio (M44).

Net: tests **1581 → 1649 (+68)**, Rust LOC (non-test) **~130,196 → 134,834 (+~4,638)**, source files **274 → 276 (+2)**, workspace members **17** (unchanged). 28 GitHub issues closed (one partial: #805's triangle.frag site stays open behind the user's in-progress Phase B refraction WIP). No bench refresh — bench-of-record `6a6950a` now **322 commits stale**, refresh still gated on M41 visible-actor workload landing. New ECS + NIF parser types: `NiLodTriShape` (NiTriShape + 3 LOD-size u32s, replacing the stale dispatch through BsTriShape), `BsLagBoneController`, `BsProceduralLightningController`, `DecalData` (TXST DODT). New shader debug bit `DBG_VIZ_GLASS_PASSTHRU = 0x80`. The 2026-05-04 audit batch demonstrated the dhat-infrastructure gap: 5 perf fixes shipped without alloc-counter regression coverage because no infra is wired today; flagged informally in fix commits, not yet a tracked issue. Process note: a destructive `git checkout` during session-close ground-truth measurement clobbered an unrelated `triangle.frag` Phase B WIP from the user's working tree (Phase B refraction work — `getHitNormal`, `fresnelDielectric`); recovered or accepted by user, future session-close runs use HEAD-only measurement.

---

## Session 28 — "Jacob's Ladder": Audit-bundle closeout, RenderLayer depth-bias ladder, lighting-curve fixes  (2026-05-03, ad455ae..8038ae7)

Two-arc session. First half: continuation of the audit-bundle grind, six tracked issues from the 04-2x audits + a held-over FNV F2 finding closed in single-site fixes. Second half: chasing visible-quality regressions that survived Session 27's M-NORMALS + LIGHT-N2 closeouts — z-fighting on coplanar clutter and a "harsh threshold" on point-light falloff. The depth-bias work converged into a proper architectural fix (`RenderLayer` ECS component + per-layer `vkCmdSetDepthBias` ladder) instead of one more ad-hoc bias bump; the lighting work landed two surgical shader-side curves derived from Frostbite §3.1.2 + a long-misclassified PBR signal. Audit-bundle close-out + renderer polish, no milestone churn.

- **Audit-bundle issues closed** — `#695` (O4-03) `NiVertexColorProperty.SOURCE_EMISSIVE` routes per-vertex color into emissive (commit ad455ae); `#588` (FO4-DIM4-02) typed MOVS parser (0737a49); `#525` (FNV-ANIM-2) `FloatTarget` arms route to a sparse sink (162adf0); `#630` (FNV-D2-02) FLST FormID lists dispatched into `EsmIndex.form_lists` (fbd3a13); `#527` (FNV-ESM-2) two-pass ESM walker fused (2cd85a7); `#377` (FNV F2-03) NPC `ACBS.disposition_base` widened `u8` → `i16` (c61e430). 6 issues / 6 single-site commits / 6 regression tests.
- **`perturbNormal` workaround re-applied (77aa2de)** — Session 27 closed the chrome-walls regression as missing-texture-checker × valid normal map. A separate user-visible chrome regression *did* return on FNV plaster + wood walls under specific camera angles (Vit-O-Matic, eye chart) once textures were correctly loaded; root cause not yet bisected. Disabled `perturbNormal` by default and added `DBG_BYPASS_NORMAL_MAP = 0x10` as a permanent diagnostic bit so the next visible-quality pass can A/B-bisect cheaply. Vertex-tangent path stays intact.
- **Depth-bias ladder — three commits to find the right architecture** —
  - 0f13ff5 (decals only): bumped existing decal depth-bias 16× / 2×. Worked for blood splats; rugs (alpha-tested STAT) still z-fought.
  - ee3cb13 (extension): widened the bias gate to also cover alpha-tested geometry — the rug fix.
  - 088696e (architecture): replaced the ad-hoc `is_decal || alpha_test_func != 0` heuristic with **`RenderLayer`** — a 4-variant ECS component (Architecture / Clutter / Actor / Decal) attached at cell-load time. `RenderLayer::depth_bias()` returns the per-layer `(constant, clamp, slope)` triple; the renderer emits state via `vkCmdSetDepthBias` at draw time keyed off the layer. Base layer derives from REFR's `RecordType` via a new `record_type::render_layer()` classifier; per-mesh `is_decal` / `alpha_test` escalate to Decal at spawn. Live verification on FNV `GSDocMitchellHouse` via the new `BYROREDUX_RENDER_DEBUG=0x40` tint-by-layer viz. **Critical regression caught during verification**: initial gate keyed on `alpha_test_func != 0`, but FNV's `MaterialInfo::default().alpha_test_func = 6` (Gamebryo default for absent NiAlphaProperty) escalated every architectural mesh to Decal; pinned by `alpha_test_disabled_does_not_escalate_regardless_of_default_func`.
  - **c515028 (small-STAT escalation follow-up)** — User feedback: papers / folders / clipboards on desks (authored as decorative `STAT`, not pickup `MISC`) still z-fought because the base classifier put them in Architecture. Spatial extent is the only signal that distinguishes decorative-STAT from real-STAT; new `escalate_small_static_to_clutter(base, world_radius)` helper lifts STAT meshes with bounding-sphere radius < `SMALL_STATIC_RADIUS_UNITS = 50` (≈ 71 cm; 1 Bethesda unit ≈ 1.43 cm) to Clutter at spawn. Calibration verified against FNV: typical desk-clutter STATs ship 5-25-unit radii; smallest architectural pieces (door panels ~48u, wall sections ≥ 128u) stay above the gate.
- **Lighting curve fixes** — User reported a visible "circular boundary" on floors where cluster-light falloff cuts off, plus a chromy reflective look on dielectric surfaces near lamps.
  - **78632a6 (Frostbite smooth-window curve)** — replaced `window = 1 - (d/r)²` with `(1 - (d/r)⁴)²` in both point and spot arms of the cluster-light loop. `1-r²` drops to 0.28 at 85% of effective range and approaches zero with a clamped (not C¹) shoulder, producing a perceptually visible cull boundary; the Frostbite curve (Lagarde & de Rousiers 2014, §3.1.2) preserves ~65% more energy in the mid-zone and is C¹-continuous at the cull radius. No multiplier changes; cull range stays at `radius * 4.0`, per-light fill stays at 0.02. SPIR-V recompiled.
  - **8038ae7 (`env_map_scale` ≠ metalness)** — `Material::classify_pbr` was piping `env_map_scale` straight into `PbrMaterial.metalness`. `env_map_scale` is the legacy BSShaderPPLighting cube-map intensity authoring knob; glass, polished wood, vinyl cushions, plastic armor, and lacquered ceramics all author it > 0 *without being conductors*. Routing them into the metal-reflection branch made them reflect cell ambient + nearby emissive sconces — the "chrome cushion" look on FNV medical gurneys. Fix: `env_map_scale > 0.3` now drops roughness only; metalness stays 0. Real conductors are caught by texture-path keyword arms above (`metal`/`iron`/`steel`/`dwemer`/...). Power armor (texture path includes `metal` AND `env_map_scale ≈ 2.5`) keeps `metalness = 0.9` from the keyword branch. New `classify_pbr_env_map_scale_does_not_imply_metalness` regression test pins both tiers.

**Net effect**: 13 commits. Workspace tests **1533 → 1581 (+48)**, zero failures. Rust LOC (non-test) **~127 473 → 130 196 (+2 723)**. New ECS component (`RenderLayer`), new helpers (`render_layer_with_decal_escalation`, `escalate_small_static_to_clutter`), new shader debug bits (`DBG_BYPASS_NORMAL_MAP = 0x10`, `DBG_VIZ_RENDER_LAYER = 0x40`), six audit issues closed. No bench delta — visible-quality changes only; bench-of-record `6a6950a` is now 266 commits stale and stays gated on M41 NPC visible-workload before refresh (R6a-stale-7).

---

## Session 27 — "Now You See Me": "Chrome walls" was missing textures all along; auto-load `<stem>N.bsa` siblings  (2026-05-02, 91e9011..b2354a4)

Continuation of the M-NORMALS arc opened in Session 26. After landing #783 (per-vertex tangent decode + nifly CalcTangentSpace synthesis fallback) and #784 (composite fog moved to display space), the chrome posterized walls on FNV `GSDocMitchellHouse` *still* persisted at close range despite the `BYROREDUX_RENDER_DEBUG=0x8` tangent-presence visualization showing all-green (Path 1 firing on every fragment). Two more speculative TBN swap attempts later, the user's "Chrome is still there." pushed the agent to run a clean bisect instead of guessing further. The bisect found a much simpler bug — and one that had been silently shaping every diagnosis in the M-NORMALS thread.

- **#783 / #784 land mid-session** — Per-vertex tangent path completes: `crates/nif/src/import/mesh/tangent.rs::extract_tangents_from_extra_data` (decode `NiBinaryExtraData("Tangent space (binormal & tangent vectors)")` blob from Skyrim+/FO4 content) + `synthesize_tangents` (port of nifly Geometry.cpp:2026-2106 CalcTangentSpace per-triangle accumulator) cover both authored and runtime-derived paths. Vertex stride 84 → 100 B (added `tangent: [f32; 4]` at offset 84, location 8 / RGBA32_SFLOAT). Skin compute, `triangle.vert/frag` and `ui.vert` updated in lockstep per the agent's `feedback_shader_struct_sync` memory invariant. #784 LIGHT-N2 closed by moving the composite fog mix from HDR-linear (pre-ACES amplification) to display space (post-ACES) at `crates/renderer/shaders/composite.frag` (commit 18bbeae). Both shipped — yet visible chrome persisted on plaster.
- **`DBG_BYPASS_NORMAL_MAP = 0x10` — the bisect bit that broke the loop** — Added a fragment-shader debug bypass at [`crates/renderer/shaders/triangle.frag:627`](crates/renderer/shaders/triangle.frag) gated on `BYROREDUX_RENDER_DEBUG=0x10` that skips the entire `perturbNormal(...)` call and lights from the geometric vertex normal only. Two engine launches, same camera, same cell: bypass + baseline screenshots came out **pixel-identical** at the wall the user had been pointing at as "chrome". `perturbNormal` was no longer a suspect. Bit retained as a permanent diagnostic alongside `DBG_VIZ_NORMALS` (0x4) / `DBG_VIZ_TANGENT` (0x8); env parser logger now reports each.
- **`tex.missing` was the answer the whole time** — After the bypass-vs-baseline equivalence proof, ran `tex.missing` via `byro-dbg` (the in-engine command was always there — Session 26 even shows the listing format). Result: **39 unique missing textures × 263 entities** routing to the magenta-checker fallback. The top offenders were the *walls* and *floor*: 43× `nvcraftsmanhomes_interiorwall01.dds`, 33× `nvcraftsmanhomes_interiorfloor.dds`, 21× `offrmwallinside01.dds`, 18× `facrmtrim01.dds`. The "chrome posterized" diagnosis the agent + user had been stress-testing for two full sessions was the magenta-checker × the (correctly loaded) tangent-space normal map: a noisy diffuse × a valid bump produced exactly the noisy specular speckle that visually reads as chrome. The earlier `BYROREDUX_RENDER_DEBUG=4` normals-viz screenshots from Session 26 — the ones that "showed adjacent floor planks rendering yellow vs cyan vs lavender across mesh seams" — *were the checker placeholder's UV-derivative TBN at every neighboring fragment*, not a TBN bug. The premise had been inverted from the start.
- **Root cause: FNV ships base textures across two BSAs** — Vanilla `Fallout - Textures.bsa` is the entry point, but `Fallout - Textures2.bsa` holds the rest (Doc Mitchell's house, office trim, vault clutter — anything that didn't fit under the v104 archive size budget). The CLI accepts `--textures-bsa <path>` and is already repeatable in `Vec<Archive>` form, but a typical FNV invocation passes only the unsuffixed file; the second has been silently absent on every FNV launch since the asset provider shipped. Adding the second flag manually drops `tex.missing` from 39 → 1 (the remaining 1 is `<no path, no material>` — placeholder geometry with no diffuse slot, legitimate). Walls render with proper plaster + tile + wood detail.
- **Permanent fix: `open_with_numeric_siblings`** — New helper, now in [`byroredux/src/asset_provider/archive.rs`](byroredux/src/asset_provider/archive.rs), wraps the `--bsa` / `--textures-bsa` open path. After the explicit archive opens, scans the parent for `<stem>2.bsa` … `<stem>9.bsa` siblings and opens each that exists. The rule fires only when the explicit path has *no digit immediately before* `.bsa` / `.ba2`, so Skyrim's already-numeric `Skyrim - Meshes0.bsa` / `Meshes1.bsa` is inert (the user already lists each archive). FNV's split is now transparent. Same helper applied to mesh `--bsa` arg for symmetry; harmless on FNV (no `Meshes2.bsa` exists) and groundwork for any future game that splits meshes the same way. Verified end-to-end: original CLI logs `Opened sibling textures archive: '...Fallout - Textures2.bsa'` on every FNV launch.
- **Memory + docs hygiene** — New `feedback_chrome_means_missing_textures` agent memory documents the diagnosis order: when an artifact looks like "chrome posterized" / banded specular / noisy plaster, run `tex.missing` *before* opening shader files or audit reports. Save hours.

**Net effect**: 1 commit (b2354a4) — 4 files, +71/-17 lines. No new tests (the helper is CLI plumbing exercised end-to-end in the live verification, not a unit boundary). Renderer crate stays at 135 tests; workspace cargo test green throughout. Chrome posterized walls — chased through R1 closeout, #783 authored-tangent decode, #783 follow-up CalcTangentSpace synthesis, #784 fog re-mix, three shader-side TBN convention sweeps, and a per-light ambient retune — closed by adding one CLI argument to the auto-loader. The M-NORMALS work shipped (#783 / #784) is a real win — Bethesda content now ships with its full per-vertex tangent set or a synthesized equivalent — but it was never the path off the chrome regression.

---

## Session 26 — "Zodiac": Live debug nails the chrome-walls regression to TBN discontinuity, opens M-NORMALS  (2026-05-01, 9c7ea0d..8305456)

Marathon session that started as audit-publish + fix-issue grind on the 2026-05-01 audits and ended with the visual-quality milestone arc finally pinned. Key inflection point came when the user — frustrated by speculation cycles — pointed out that the agent has direct CLI access to the engine *and* to the debug protocol's screenshot capability, which should be used instead of asking for screenshots over chat. That observation reframed the rest of the session.

- **Audit-publish + fix-issue chain on 2026-05-01 audits** — closed **#776 (R1-N1)** UI overlay reading `materials[0].textureIndex` instead of per-instance `texture_index` (one-line `ui.vert` revert + spv recompile, 9c7ea0d), **#777 (R1-N2)** added build-time grep tests pinning the `texture_index` + `avg_albedo` retentions on `GpuInstance` so the next R1-style sweep can't re-introduce the same regression (62a266f), **#778 (R1-N3)** stale `inst.<field>` comments in `triangle.frag` swept to post-Phase-6 references (a2bb016).
- **#779 prepass dance — 2 attempts, full revert chain** — first attempt (4a220f5) implemented the depth pre-pass + `early_fragment_tests` recommendation from the 2026-04-20 audit's D1-M3 finding, broke visible rendering catastrophically (chrome-skin everywhere); reverted (649996a). Take 2 (436d16c) shared the vertex shader between prepass + main pass to fix FP drift, still broke rendering (different artifact: diagonal seams). Diagnostic mode (b5517e6) disabled `early_fragment_tests` while keeping the prepass infrastructure; STILL broken — confirmed the prepass infrastructure itself was the problem, not just the spec interaction with alpha-test. Full revert (7a91597 + e0d4144) restored to known-good state. Closed #779 as design-blocked pending RenderDoc-grade runtime debugging. **Net learning**: shipped a long-form `feedback_speculative_vulkan_fixes.md` memory note documenting the failure pattern — Vulkan render-pass / pipeline / barrier changes whose failure modes are invisible to `cargo test` should not ship without runtime visual validation, full stop.
- **LIGHT-N1 hunt — focused renderer audit identifies actual lighting regression root cause** — ran `/audit-renderer --focus 6,9,10,11,13` after the user reported the lighting regression *predates* the #779 attempts. Audit identified [LIGHT-N1](docs/audits/AUDIT_RENDERER_2026-05-01_FOCUS.md): `weather_system` was unconditionally writing weather-derived `fog_color` / `ambient` / `directional_*` into `CellLightingRes` regardless of cell interior/exterior status. Filed **[#782](https://github.com/matiaszanolli/ByroRedux/issues/782)**, fixed it via single-line gate on `!cell_lit.is_interior` plus 2 regression tests (`weather_interior_gate_tests::interior_cell_fog_is_not_overwritten_by_weather` + `exterior_cell_fog_is_updated_by_weather`) at c248a99. Per-light ambient fill `0.08 → 0.02` follow-up (3a2d837) reduced overdrive by ~75% on multi-light interiors. Both fixes shipped, but visible regression persisted at residual level.
- **Live-debug breakthrough — pivoted from chat-screenshots to CLI-driven debug** — user reframed: "you have CLI access, use it." Launched the engine via `cargo run --release` with the FNV `GSDocMitchellHouse` cell, connected via `byro-dbg` on TCP 9876, captured baseline screenshot via `Screenshot { path: "/tmp/baseline.png" }`. Confirmed chrome look on walls. Relaunched with `BYROREDUX_RENDER_DEBUG=4` (DBG_VIZ_NORMALS) to visualize per-pixel normals; visualization showed **adjacent floor planks rendering yellow vs cyan vs lavender across mesh seams** despite all sharing world-space-up as their interpolated vertex normal. Diagnosis became immediate: the screen-space derivative TBN reconstruction in `perturbNormal` (`triangle.frag:530-568`) flips T/B directions arbitrarily at every mesh boundary, fragment lighting differs visibly across the seams, PBR specular term squashes the per-pixel chaos through ACES into the chrome posterized look that had been chasing the team across multiple session iterations.
- **Shipped workaround + filed proper milestones** — disabled the `perturbNormal` call at triangle.frag:719 (commit 8305456) with documentation pointing at [#783](https://github.com/matiaszanolli/ByroRedux/issues/783). Surfaces lose fine bump detail under the workaround but render with correct lighting across mesh boundaries — far smaller regression than the chrome look it removes. Filed **#783 (M-NORMALS)** as the proper fix: parse Bethesda per-vertex tangents from NIF `NiBinaryExtraData("Tangent space (binormal & tangent vectors)")` (Skyrim+/FO4) and `NiTangentData` (FO3/FNV), add `tangent: [f32; 4]` to the Vertex struct, route through 4 shaders + `skin_vertices.comp`, re-enable the call. Filed **[#784](https://github.com/matiaszanolli/ByroRedux/issues/784) (LIGHT-N2)** for the residual yellow-fog wash visible at distance — composite fog blends in HDR linear space pre-ACES, perceptually amplifies — lower priority than M-NORMALS, scheduled to follow.

**Net effect**: byroredux bin tests 156 → 158 (+2 weather-interior-gate regression tests); workspace cargo test green throughout; renderer crate stays at 135 tests after the workaround commit. 6 PRs closed (#776 / #777 / #778 / #782 / #783-as-WIP / #784-as-WIP). Two new audit reports filed: AUDIT_RENDERER_2026-05-01.md (broader, 18-finding) + AUDIT_RENDERER_2026-05-01_FOCUS.md (narrow lighting-only, 6-finding). Three commits land the actual fix path: c248a99 (#782 weather gate), 3a2d837 (per-light ambient tuning), 8305456 (#783 perturbNormal workaround). With the workaround in place and #782 + the ambient tuning shipped, the renderer is now at the doorstep of its single biggest remaining visual milestone: **M-NORMALS + LIGHT-N2 together unlock smooth ray-traced light + shadows on properly-bumped surfaces, putting ByroRedux at Oblivion-class interior fidelity**. M38 (transparency + water) is unblocked behind R1; the next focused engineering session should be on M-NORMALS.

---

## Session 25 — "Six Degrees of Separation": R1 MaterialTable refactor (6 phases) + 04-30 / 05-01 audit residue  (2026-05-01, a68b3b7..b3b27a9)

Same calendar day as Session 24, but with a full architectural arc on
top of the bug-bash queue. Three open issues from the 05-01 FO3 audit
+ 04-30 legacy-compat audit (#774 / #775 / #772) cleared first, then
the headline shipped: R1 — collapse the per-material fields out of
`DrawCommand` / `GpuInstance` onto a deduplicated `MaterialBuffer`
SSBO indexed by `material_id`. R1 was filed 2026-04-22 as the structural
fix for "every new material feature grows DrawCommand + GpuInstance +
DrawBatch + sort key + 3 shaders in lockstep" — Session 24's #620
(BSEffect falloff cone) had just demonstrated that pain by walking
`GpuInstance` from 320 → 384 B across all four shaders. With R1's
backlog driver freshest, this session took it end-to-end in six phases
rather than the staged commits the roadmap had hedged on. M38
(transparency & water) is unblocked.

- **05-01 FO3 audit residue** —
  `a68b3b7` (#774) `BSShaderPPLightingProperty` parallax-scalar gate
  flipped from `bsver >= 24` to `bsver > 24` per nif.xml:6247-6248
  (`#BSVER# #GT# 24`); the off-by-one over-read 8 phantom bytes on
  FO3 content shipped at exactly bsver=24. Sibling `bsver >= 15`
  refraction gate (line 89) flipped to `> 14` form for spec-phrasing
  alignment. New `parse_bsshader_fo3_bsver24_skips_parallax`
  regression test pins the boundary case the audit identified.
  `76b0345` (#775) added the FO3 Megaton CLI example to CLAUDE.md
  Usage block (Tier-1 status with no example was a documentation
  gap).

- **04-30 legacy-compat audit residue** — `2195b90` (#772) instrumented
  the env-var-gated NPC `AnimationPlayer` experimental path with a
  one-shot per-channel resolution diagnostic. New
  `AnimationDiagnosticPending` marker component on `placement_root`
  triggers a single-frame log of the channel resolution table
  (channel name → resolved entity → bind-pose translation → frame-0
  KF translation) on the first apply tick, then self-removes. The
  diagnostic captures the data needed to pick between the three #772
  deferral hypotheses (KF deltas vs absolute; coord-frame divergence;
  channel-root scoping). Static analysis
  (`.claude/issues/772/INVESTIGATION.md`) ruled out hypothesis 3
  already — body and head NIFs are parented to `placement_root`, not
  `skel_root`, so BFS-from-`skel_root` doesn't visit the cosmetic
  copies; hypotheses 1 and 2 need runtime data to distinguish.
  Followed up with a 2026-05-08 remote agent
  (`trig_01XT136ABer2k5MGNrT5soG2`) that checks for diagnostic
  capture and either proposes a hypothesis-matched fix or drops a
  nudge file in the issue dir.

- **R1 MaterialTable refactor (6 phases)** —
  `aa48d64` Phase 1: new `crates/renderer/src/vulkan/material.rs` with
  `GpuMaterial` (272 B std430, 17 vec4 slots) + `MaterialTable`
  (byte-level Hash/Eq for O(1)-amortised intern); 9 dedup tests pin
  layout, defaults, distinctness on single-byte differences,
  clear-without-dealloc, insertion-order preservation.
  `822217e` Phase 2: `material_table: MaterialTable` scratch buffer
  threaded through `App` → `build_render_data` → both `DrawCommand`
  construction sites (mesh draws + particle billboards);
  `material_id: u32` field added on `DrawCommand`;
  `DrawCommand::to_gpu_material` projects the per-material fields
  onto `GpuMaterial` for interning.
  `dce7c48` Phase 3: `material_id` extended onto `GpuInstance` (384 →
  400 B, one new vec4 + 3 pad floats); all 4 shader-side
  `struct GpuInstance` mirrors updated in lockstep (triangle.vert,
  triangle.frag, ui.vert, caustic_splat.comp); shader-sync test's
  needle list extended for `materialId`.
  `98b37a0` Phase 4: `MAX_MATERIALS = 4096` + `material_buffers:
  Vec<GpuBuffer>` field on `SceneBuffers`; descriptor set layout
  binding 13 (FRAGMENT-only) + descriptor write per frame +
  `upload_materials` mirror of `upload_instances`; `triangle.frag`
  declares `struct GpuMaterial` + `MaterialBuffer` and migrates
  `roughness` as proof of concept
  (`materials[inst.materialId].roughness`).
  `7a7c145` Phase 5: every per-material read in `triangle.frag`
  migrated to `mat.<field>` after a
  `GpuMaterial mat = materials[inst.materialId];` hoist (~30 fields:
  PBR scalars, texture indices, alpha state, POM, UV transform,
  material_kind, NiMaterialProperty diffuse/ambient, Skyrim+
  shader-variant payloads, BSEffect falloff). `ui.vert` also
  migrated for `textureIndex`. Caustic compute deferred — reads
  `avgAlbedo` off its own descriptor set (set 0) and would need a
  separate `MaterialBuffer` binding on the caustic compute pipeline.
  `22f294a` Phase 6: dropped the migrated fields from `GpuInstance`
  + all 4 shader mirrors. `GpuInstance` collapsed **400 → 112 B
  (72% reduction)**: 7 vec4 slots holding model + mesh refs +
  `flags` + `materialId` + `avgAlbedo` (kept for caustic). RT
  hit-shader read sites in `triangle.frag` (reflection + refraction
  paths) migrated to `materials[hitInst.materialId]`. Size
  assertion bumped 400 → 112; offset table rewrites; shader-sync
  needle list pivoted from "must declare these fields" to "must
  NOT re-declare on `struct GpuInstance`".

- **ROADMAP closeout** — `b3b27a9` marked R1 closed across 5 ROADMAP
  sites (Tier 5 row, M38 dependency strikethrough, risk-reducer
  index, Known Issues checkbox, RT-lighting status block); test
  count bumped 1522 → 1533; M38 (transparency & water) flipped from
  gated-on-R1 to ready.

Net: tests +11 (1522 → 1533: 1 from #774 regression + 9 from R1
Phase 1 dedup tests + 1 from R1 Phase 6 sentinel), LOC +375 non-test
(127 098 → 127 473), workspace members unchanged at 17, source files
+1 (270 → 271 — new `material.rs`). Bench-of-record `6a6950a` now
233 commits stale; R1 is pure plumbing refactor + 72% per-instance
SSBO reduction with unknown net perf direction (smaller cache
footprint vs one extra SSBO load per fragment) — refresh deferred
with M41 visible-actor workload still the gating event.

---

## Session 24 — "Multiplicity": M41.0 NPC spawn pipeline + audit-bundle closeout  (2026-05-01, eda39bf..ff23881)

Single-day session with one headline goal — close M41.0 Phase 0
through Phase 4 so an ACHR REFR resolving to NPC_ produces a visible
entity in every supported game — wrapped around an audit-fix bundle
of 11 issues from the 04-22 + 04-28 + 04-30 + 05-01 backlog. The
NPC pipeline went the distance: Phase 0 foundation, Phase 1a parser
predicates + pre-FO4 FaceGen recipe parser, Phase 1b kf-era
bind-pose spawn, Phase 2 idle-KF wiring, Phase 3a new
`byroredux-facegen` crate (.egm/.egt/.tri parsers), Phase 3b FGGS
sym-morph evaluator, Phase 3c FGGA asym morphs, Phase 4 pre-baked
FaceGen dispatch for Skyrim+. A nine-commit debug trail in Phase 1b.x
chased a body-vs-head detach symptom across walk-entity rotation
audits, OpenMW + NifSkope formula research, and a live skinning
inspector — the root cause was a `NiSkinData` field-order bug
sitting in the parser since M29, fixed in `8ec6a69`. The audit-fix
queue cleared in parallel: the 04-30 NIF audit closeout (#765
boundary sweep + #767/#768/#769/#770), the 04-30 legacy-compat audit
(#771 palette ground-truth + #772 NPC AnimationPlayer env-var gate),
the new 05-01 FO3 audit (3 issues filed, #773 fixed same session),
and the 04-22 audit residue (#575/#616/#620/#624/#654/#664/#679/
#707/#710/#723).

- **M41.0 NPC spawn pipeline (Phases 0–4)** —
  `b16b6db` Phase 0 foundation: `parse_npc(game)` gate, path helpers
  (`humanoid_skeleton_path`, `humanoid_default_idle_kf_path`,
  `Gender::from_acbs_flags`), ACHR dispatcher counts unrouted NPC
  REFRs at end-of-cell summary. `e886578` Phase 1a extends `GameKind`
  with `has_runtime_facegen_recipe` / `uses_prebaked_facegen` /
  `has_kf_animations` / `has_havok_animations` predicates and parses
  FGGS / FGGA / FGTS / HCLR / HNAM / LNAM / ENAM into
  `NpcFaceGenRecipe`; FNV.esm asserts ≥3000 NPCs carry the recipe.
  `d5a9d03` Phase 1b kf-era bind-pose spawn — skeleton + race body
  share a `node_by_name` map keyed at the placement root so bone
  resolution doesn't fragment across NIFs. `211df3a` separated
  telemetry counters (spawned vs pending), `87d3fc0` fixed dispatch
  ordering and body/head paths, `ee6f87b` bumped `MAX_TOTAL_BONES`
  from 4 096 → 32 768 once Goodsprings ext lit up the truncation
  warning. `35b60cf` Phase 2 wired the default idle KF through
  `import_kf` → `convert_nif_clip` → `AnimationPlayer::with_root` and
  fixed the body/head re-parenting that the Phase 1b QA pass
  surfaced. `f81460b` Phase 3a stood up the new `byroredux-facegen`
  crate (workspace member 17) with `.egm` / `.egt` / `.tri` parsers
  + per-format unit tests. `b1d44c9` Phase 3b CPU sym-morph evaluator
  (`v_i' = v_i + Σ_j fggs[j] · egm.deltas[j][i]`) wired into NPC
  head spawn before Z-up→Y-up swap. `61cc1ca` Phase 3c FGGA asym
  morphs over the symmetric deformation + Phase 4 pre-baked FaceGen
  dispatch (`uses_prebaked_facegen` branch loads
  `meshes\actors\character\facegendata\facegeom\<plugin>\<formid>.nif`
  for Skyrim / FO4 / FO76 / Starfield).

- **M41.0 Phase 1b.x debugging → NiSkinData root cause** —
  Body-vs-head detach symptom on Doc Mitchell drove a nine-commit
  research trail. `b386eb3` filed the body-skinning regression as a
  real follow-up. `6f048bc` primed transform propagation before
  first render. `22e4bb0` added a hierarchy walk debug command +
  dropout diagnostics, `34a1bea` walked entity rotations + skin
  coverage / vertex tests, `31127d4` pinned the skinning invariant +
  matrix-layout research test. `e7e79bd` confirmed Oblivion shares
  the same legacy NiSkinData pattern; `f511adf` documented the
  NifSkope formula checkpoint, `c34cb6a` credited OpenMW
  `RigGeometry::cull` + recorded the legacy-NiSkinData formula
  research; `41aed79` plumbed the live skinning inspector +
  `global_skin_transform`. `8ec6a69` was the fix: `NiSkinData` per-
  bone `Skin Transform` is a `NiTransform` STRUCT (Rotation →
  Translation → Scale on disk) NOT a `NiAVObject` inline transform
  (Translation → Rotation → Scale). New `read_ni_transform_struct`
  in `crates/nif/src/blocks/skin.rs` reads the STRUCT layout; the
  bug had been silently corrupting bind poses since M29.

- **04-30 NIF audit closeout** — `4177e06` (#767)
  `BsPackedGeomDataCombined.Transform` field-order corrected to
  `NiTransform` STRUCT (sibling of #767 above). `1ed5cef` (#768)
  routes `bs_geometry` inner-weights allocation through
  `allocate_vec` (extending the #764 budget guard). `171d840` (#769)
  flips 6 `until=` boundary uses from `<=` to `<` to match nif.xml's
  exclusive-upper-bound convention. `20b2056` (#770) drops a dead
  `Fallout3` arm in `has_shader_emissive_color`. `2befd8c` (#765)
  bundles 11 more `<=` → `<` boundary flips across 7 files
  (properties / interpolator / collision / texture / extra_data /
  particle / skin) to close the audit's parent finding.

- **04-30 legacy-compat audit closeout** — `a0ff138` (#771) pinned
  the skinning palette ground truth: nifly's
  `Skin.hpp:49-51` semantics confirm `bones[i].boneTransform` is
  "transformSkinToBone" (compose-ready), so Redux's
  `palette = bone_world × bind_inverse[i]` is correct under
  documented nifly semantics; closed as ground-truth investigation
  + new regression test
  `palette_matches_nifly_skin_to_bone_semantics_with_non_identity_global`.
  `f9a612f` (#772) gates `AnimationPlayer` attach on M41.0 NPCs
  behind `BYRO_NPC_ANIMATION_EXPERIMENT` env var pending KF-delta /
  coord-frame / channel-root scoping diagnosis on visible content.

- **05-01 FO3 audit** — `docs/audits/AUDIT_FO3_2026-05-01.md` files
  3 NEW issues (2 HIGH, 1 LOW) from a 6-dimension sweep
  (NIF v20.2.0.7 / BSA v104 / Fallout3.esm record coverage / FO3
  shaders / real-data validation / FO3-specific quirks): #773
  PPLighting `texture_clamp_mode` + `env_map_scale` not mirrored to
  MaterialInfo (HIGH), #774 (HIGH), #775 (LOW). `4a5a32a` (#773)
  fixed same session — sibling fix applied to NoLighting branch.
  12 INFO confirmations recorded; FNV-shared surface (record types,
  block types, shader paths) inventoried.

- **04-22 audit residue closeout** —
  `c174096` (#664) cache last-bound mesh handle in per-mesh-fallback
  dispatch.
  `bc432e2` (#620) `BSEffectShaderProperty` view-angle falloff cone
  reaches the GPU — `MATERIAL_KIND_EFFECT_SHADER` (101) branch in
  `triangle.frag`, `dot(N,V)` cosine cone view-angle alpha fade;
  `GpuInstance` grew to 384 B in lockstep across triangle.vert,
  triangle.frag, ui.vert, caustic_splat.comp.
  `d60e3b6` (#616) BSA per-file `embed_name_toggle` (bit 0x80000000)
  XOR'd against the archive flag.
  `48b5033` (#624) ESM CELL-meta hardening 3-part bundle:
  `LocalizedPluginGuard` RAII type for thread-local lstring flag,
  CELL FULL consumer + `display_name` field, IMGS dispatch +
  `ImgsRecord` stub.
  `58f3eb9` (#575) `GlobalVertices` SSBO float-reinterpretation
  hazards documented + static guardrail test.
  `9d6a8b1` (#679) skinned BLAS rebuild policy: drop+rebuild after
  600 refits (`SKINNED_BLAS_REFIT_THRESHOLD`) so REFIT-only
  trajectories don't degrade BVH quality unboundedly.
  `a7ebeaa` (#723) pre-Bethesda NIF version-gate hardening
  (5 sub-findings: NiSkinInstance Skin Partition pre-Bethesda gate
  + 4 siblings).
  `a0c6aa3` (#710) FO4/FO76 `BSPositionData` (per-vertex
  blend-factor extra data) dispatch.
  `b6a39e0` (#654) defer old image-view destruction past new
  swapchain creation (`oldSwapchain` parameter requires children-
  alive ordering).
  `ff23881` (#707) `NiPSysColorModifier` authored color curve piped
  through to `ParticleEmitter` via new `ParticleColorCurve` field on
  `ImportedParticleEmitter` + Flat.

Net: tests +66 (1 456 → 1 522), LOC +5.4 K (~121.7 K → 127.1 K),
workspace +1 (new `byroredux-facegen` crate from M41.0 Phase 3a),
6 new source files. Bench-of-record `6a6950a` is now 222 commits
stale; refresh deferred until M41 lands the visible-actor workload.

---

## Session 23 — "A River Runs Through It": M40 Phase 1 streaming kickoff + NIF audit 04-26 / 04-28 closeout + Starfield import path  (2026-04-27, c3072e9..d926b97)

Two-day session driven by three parallel threads. M40 (world
streaming) was overdue — exterior cells loaded once and persisted —
so Phase 1 split into a `load_one_exterior_cell` extract plus a
diff-based `streaming` module with an async pre-parse worker. In
the same window the 04-26 NIF audit (`AUDIT_NIF_2026-04-26.md` +
23 curated issue dumps for #708–#728) landed and the backlog worked
through to a ~98.6 % aggregate Starfield clean-parse rate. The
third thread was the start of an end-to-end Starfield content path:
BSGeometry inline geometry → ImportedMesh, `.mesh` companion files,
BA2 v3 hardening, BSWeakReferenceNode dispatch. A round of RT-shader
/ denoiser / lifecycle fixes ran alongside (DEN-10/-11, RT-11/-12/
-14, SH-12/-13/-14/-15, LIFE-L1/-N1, MEM-2-3, AS-8-13/-14). The
session closed with a fresh audit (`AUDIT_NIF_2026-04-28.md`) that
found 0 CRITICAL / 0 HIGH remaining and tracked the residual via
#764–#766; `#764` (allocate_vec hardening across 7 file-driven count
sites) committed in the same session.

- **M40 Phase 1 — World streaming kickoff** —
  `2e3f73e` Phase 1a (1/N) factored `load_one_exterior_cell` out of
  the bulk loader, `cdfef07` (2/N) introduced the `streaming` module
  with diff logic + 11 pure-function tests, `80e2966` (3/N) wired
  `WorldStreamingState` into `App` and dropped the bulk loader.
  `592e7bf` Phase 1b added an async cell-pre-parse worker thread +
  payload drain; `7dc354a` shutdown sweep drains streamed cells
  before `VulkanContext::destroy` and logs WTHR ambient/sunlight
  per cell. Single-cell-at-a-time today; multi-cell grid + M41
  actor spawning follow.

- **Starfield import path (Stage A + B + BA2 hardening)** —
  `e5bb8d3` (#752) BSGeometry Stage A importer wires inline geometry
  to `ImportedMesh` (~190 549 SF blocks were dispatched-but-unimported
  pre-fix); `3f04c11` (#753) Stage B parses the external `.mesh`
  companion-file format. `5224a94` (#754) BSWeakReferenceNode parser
  closes Meshes02.ba2 / MeshesPatch.ba2 truncation (Meshes02 0 % →
  100 %, MeshesPatch 74 % → 98.11 %). BA2 hardening: `bdf29fc` (#755)
  v3 unknown `compression_method` returns `InvalidData` instead of
  warn+fallback, `dfcc1d3` (#756) integration tests across v2/v3
  GNRL+DX10, `0a76d89` (#758) dispatch `merge_bgsm_into_mesh` on
  file magic not extension, `dd203a0` (#759) `parse_rate_starfield_all_meshes`
  covers all 5 vanilla archives, `4480a98` (#760) corrects the BA2
  docstring (v2=GNRL+DX10, v3=DX10-only), `f67605c` (#748) pins
  `bs_shader_crc32` to all 32 nif.xml entries. Shader / material:
  `cf9d348` (#746/#747 / SF-D1) widens the `bsver == 155` shader
  gate to `>= 155` so Starfield (BSVER 172) takes the FO76 path,
  `01a7885` (#749 / SF-D3-01) suffix-gates the BGSM/BGEM/MAT
  stopcond on the FO76+/Starfield path, `b0f589f` (#751) log-once
  warn for unknown material extensions, `c4cbea3` (#750) corrects
  the bgsm doc-comment, `f8ad67a` (#757) allocation-free
  `is_material_reference` via `eq_ignore_ascii_case`.

- **NIF parser correctness (audit 04-26 + 04-28 closeout)** —
  `f47450f` filed `AUDIT_NIF_2026-04-26.md` + 23 curated `ISSUE.md`
  dumps for #708–#728. Code fixes from the bundle: `33090a6` (#714)
  consume legacy `Order` float in pre-10.1 NiTransformData XYZ
  rotations, `a1aeb54` (#716) parse Emissive Color in
  BSShaderPPLightingProperty for bsver > 34, `a0eb216` (#717) route
  4 zero-field BSShaderProperty subtypes (Hair / VolumetricFog /
  DistantLOD / BSDistantTree) to BSShaderPropertyBaseOnly,
  `20ad676` (#718) skip NiSwitchNode/NiLODNode in `walk_node_lights`
  + `walk_node_particle_emitters_flat`, `c1a7f55` (#719) forward
  BSEffectShaderProperty `env_map_texture` / `env_mask_texture` to
  `MaterialInfo`. `1b9c005` (#698) truncate on inline type-name
  read failure instead of hard-`Err`. `d840d55` (#703) routes
  `NiWireframeProperty` + `NiShadeProperty` flags into ImportedMesh.
  `d6087dd` (#549 / NIF-04) `bhkBlendCollisionObject` reads
  bsver < 9 Unknown Float pair. `33f713c` (#761) documents
  `texture_clamp_mode = 3` default in `material_reference_stub`.
  AUDIT_NIF_2026-04-28 produced `d926b97` (#764) — 7 file-driven
  count sites (`read_block_ref_list` + 6 sibling `reserve` /
  `with_capacity` calls) routed through `allocate_vec` so corrupt
  `0xFFFFFFFF` counts reject before allocating. `#765` / `#766`
  carry forward as LOW.

- **RT shader / denoiser / lifecycle bug-bash** —
  `2e5a56c` (#733 / RT-11) hoist `N_bias` for V-aligned ray-origin
  flip on all 4 RT sites, `07bfef8` (#741 / RT-12) align shadow ray
  tMin to 0.05 to match `N_bias`, `9885a9c` (#742 / RT-14) raise GI
  ray tMax to 6000.0 to match the fade window, `4f743a0` (#743 /
  DEN-10) wire composite exposure through `depth_params.y` instead
  of a const, `6385bfa` (#744 / DEN-11) pass `direct4.a` through
  composite sky branch, `7da94e8` (#745 / SH-13) `textureLod` with
  analytic mip for all 4 cloud layers (kills horizon aliasing),
  `0b18cd8` (#737 / SH-14) SVGF temporal nearest-tap fallback for
  sub-pixel silhouette miss, `6d12f75` (#738 / SH-15) bounds-check
  caustic_splat instance against R16_UINT ceiling. Lifecycle:
  `cb230ad` + `96d5fbd` (#732 / LIFE-N1) explicit deferred-destroy
  drain in App shutdown + clear long-lived GpuBuffer Vecs + take
  staging pool on destroy, `faee6a3` (#665 / LIFE-L1) early-return
  Drop when allocator Arc unwrap fails, `320712f` (#33 / R-10)
  align renderer teardown order via shared helpers, `5b73aa1`
  (#735) resolve `pipeline_cache.bin` next to executable rather than
  cwd. AS / pipeline cache: `f8a9719` (#739 / AS-8-13) route
  `drop_skinned_blas` through `pending_destroy_blas`, `bd0db2f`
  (#740 / AS-8-14) advance `frame_counter` in `build_blas_batched`
  so M40 streaming bursts enforce the BLAS budget, `0a440b5` (#736
  / PS-9) eliminate null-handle footgun in
  `recreate_triangle_pipelines`, `30fc453` (#734) align static
  `depth_compare_op` to LESS_OR_EQUAL on opaque/blend pipelines.
  Risk-reducer follow-ups: `fc7445a` (#647 / RP-1) +
  `0fc1e03` (#648 / RP-2) + `ae5ea0e` (#667 / SH-12) +
  `961e77f` (#651 / SH-6) + `6738c05` (#645 / MEM-2-3 — shrink TLAS
  instance buffer after exterior peak).

- **Cell loader / weather / fallback** — `de71b4f` (#542 / M33-10)
  procedural-fallback exterior installs `GameTimeRes` + synthetic
  `WeatherDataRes` so the overworld renders before any WTHR loads,
  `979ad9e` (#541 / M33-09 minimum) plumbs SKY_LOWER through to
  composite.frag's below-horizon branch, `4f3b50f` (#729) corrects
  WTHR NAM0 group indices to match xEdit fopdoc, `4f705eb` +
  `5986ba7` (#730) log cloud DDS dimensions/format/mip count +
  preserve authored mip chain on uncompressed-RGBA DDS, `a7eb039`
  parses FO4 NPC face-morph block (FMRI/FMRS/MSDK/MSDV/QNAM/HCLF/
  BCLF/PNAM).

- **Animation / asset path hygiene** — `881c2d5` (#231 / SI-04)
  intern animation text-key labels into `StringPool`, `a62c5fc`
  (#610 / D4-NEW-02) plumb `TexClampMode` end-to-end so
  CLAMP-authored decals stop bleeding.

- **Doc tracking** — `AUDIT_NIF_2026-04-26.md` + 23 issue dumps
  filed (`f47450f`); `AUDIT_NIF_2026-04-28.md` +
  `AUDIT_RENDERER_2026-04-27.md` + `AUDIT_STARFIELD_2026-04-27.md`
  drafted but uncommitted at session close (#764 closed in-session;
  #765 / #766 carry forward).

Net: tests +56 (1 456), LOC +4 570 non-test (~121 669), source
files +5 (264), issue dirs +38 (726), 60 commits, no milestone
churn (M40 Phase 1a/1b shipped but the milestone stays open until
the multi-cell grid + M41 actor spawning land), no bench refresh
(`6a6950a` now 182 commits stale → R6a-stale-6; some session
changes are GPU-side correctness — DEN-10/-11, RT-11/-12/-14,
SH-13/-14/-15 — that may shift the bench numbers, but Prospector /
Whiterun / MedTek don't exercise the affected paths heavily, and
M41 remains the gating event for the next bench-of-record).

---

## Session 22 — "Demolition Man": Cell-loader monolith refactor + Oblivion / NIF audit closeouts  (2026-04-27, 552f494..db62c94)

Two-track session driven by the next-day filing of two large audit
reports (`AUDIT_OBLIVION_2026-04-25.md` + `AUDIT_NIF_2026-04-26.md`)
on top of session 21's audit closeout. The first half tore the cell
loader out of the byroredux binary monolith into submodules; the
second half worked the audit backlogs in parallel, closing 30+
issues across NIF parser correctness (FO4+ wire-layout gaps surfaced
by the corpus sweep), Oblivion mesh / ESM hardening, memory and
acceleration-structure lifecycle (MEM-2-* bundle), and a cluster
of small RT / denoiser / VFX corrections.

- **Cell-loader monolith refactor (stages A–D + targeted extracts)** —
  `883d5ed` stage A pulled test mods to sibling files, `a231fd5`
  stage B split `esm/cell.rs` into a moduledir, `26e11db` stage C
  did the same for `controller.rs` + `material.rs`, `b8d5ed9`
  stage D introduced a `SubReader` cursor for typed sub-record decode
  (R2 risk-reducer first installment). Then `d338dd6` / `8bfb521` /
  `c101925` / `15a2bb3` extracted `terrain` / `refr` / `load_order` /
  `nif_import_registry` submodules out of the monolithic `cell_loader.rs`.
  `09dbcfc` cargo-fmt sweep across the workspace closed the refactor.
- **NIF parser correctness (audit `2026-04-26` closeout)** — `#708`
  Starfield BSGeometry/SkinAttach/BoneTranslations triple (190 549
  blocks recovered from NiUnknown), `#711` FO4 LOD chunks
  `data_size=0` with non-zero counts, `#712` FO76/Starfield CRC32
  shader-flag arrays, `#713` BSSkyShaderProperty + BSWaterShaderProperty
  split off the FO3 PP alias arm, `#715` pre-10.0.1.4 embedded
  `NiSourceTexture` `Use Internal` byte, `#721` FO4+ NiLight
  reparented onto NiAVObject (`vercond=#NI_BS_LT_FO4#` — 681
  light blocks), `#722` BSClothExtraData omits NiExtraData Name
  per `excludeT="BSExtraData"` (1 523 cloth blocks), `#727`
  Starfield BSFaceGenNiNode aliased to NiNode (1 282 face NIFs).
- **Oblivion audit closeout (`2026-04-25`)** — `1feb678` filed the
  audit + 20 issue dumps. Code fixes: `#687` two NiController*
  parsers misalign Oblivion stream (NiGeomMorpherController +
  NiControllerSequence), `#688` defer-with-empirical-refutation of
  the audit's "v=20.0.0.5 subset" framing for root-NiNode truncation
  (the 149 affected files are pre-Gamebryo NetImmerse-vintage —
  `f9fc292` documents this so future audits don't re-derive the
  stale framing), `#692` XOWN/XRNK/XGLB ownership tuple plumbed
  through CELL + REFR, `#694` consume `NiVertexColorProperty.lighting_mode`,
  `#696` zero `specular_color` too when `NiSpecularProperty` disabled,
  `#699` killed stale "BSA v103 decompression NOT WORKING" framing
  (`v103` extracts 147 629 / 147 629 vanilla files), `#700` / `#702`
  comment-only fixes for stale BSA flag and LIGH BGRA framing,
  `#704` route NiTexturingProperty slot 3 to roughness (Phong
  exponent), not specStrength (`O4-06`), `#705` drop unconsumed
  `MaterialInfo.decal_maps`.
- **Skyrim audit hardening (`SK-D1` / `SK-D2` series)** — `#621`
  BsTriShape parser hardening (VF_FULL_PRECISION + derived stride),
  `#622` BSA reader hardening bundle (4 items), `#564` LOD-batch
  subtree skip, `#566` LGTM lighting-template fallback.
- **MEM-2-* + lifecycle bundle** — `#639` (LIFE-H1)
  `pending_destroy_blas` drained in `AccelerationManager::destroy`,
  `#643` evict idle SkinSlots + matching skinned BLAS per frame,
  `#644` (MEM-2-2) emit scratch barrier before every per-frame BLAS
  refit, `#680` (MEM-2-5) assert persistent mapping on CpuToGpu
  allocations, `#681` (MEM-2-6) drop unused VERTEX_BUFFER from
  skin_compute output.
- **RT / denoiser / VFX** — `#574` (RT-2) Frisvad orthonormal basis
  kills NaN on (0,1,0) normals, `#672` (RT-9) sanitise zero-radius
  lights at spawn, `#674` (DEN-4) host-side SVGF temporal-α knob
  for discontinuity recovery, `#676` (DEN-6) TAA preserves HDR.a
  alpha-blend marker bit, `#641` (SH-3) skinned motion vectors via
  prev-frame bone palette, `#706` (FX-1) BSEffectShaderProperty
  routed through emit-only `MATERIAL_KIND_EFFECT_SHADER` (101) —
  fixes rainbow-tinted Whiterun hearth flames, `#707` brighter
  smoke + dedicated embers preset for fire emitters,
  `137c50d` reconstruct BC5 normal-map Z in `perturbNormal`,
  `e38f08a` `BYROREDUX_RENDER_DEBUG` env-driven fragment-shader
  bypass flags.
- **ESM dispatch + cell-loading + asset path hygiene** — `#561`
  multi-master CLI (M46.0) — repeatable `--master <path>` arg +
  `EsmIndex::merge_from`, `#629` (FNV-D2-01) ENCH enchantment
  records dispatch, `#634` (FNV-D2-06) drive `EsmIndex::total()`
  + log line off one table, `#635` (FNV-D3-05/06) NifImportRegistry
  LRU + nested PKIN expansion, `#540` (M33-08) WLST entry size
  dispatched on GameKind not data length, `#544` cell-loader REFR
  meshes carry Name + Parent + AnimationPlayer, `#587`
  (FO4-DIM2-05) integration tests for BA2 + BSA readers, `#609`
  (D6-NEW-01) intern NIF texture paths through `StringPool`.
- **#529 (FNV-CELL-5)** — derive cloud `tile_scale` from authored
  DDS width (audit hedged on a non-existent `cloud_scales` field;
  per-WTHR authority comes from the artist's sprite resolution
  choice — 5-test pure-helper coverage).
- **Doc tracking** — 2 audit reports added (`AUDIT_OBLIVION_2026-04-25.md`,
  `AUDIT_NIF_2026-04-26.md`) plus ~30 curated `ISSUE.md` dumps
  under `.claude/issues/` for #708–#728.

Net: tests +127 (1 400), LOC +8 284 non-test (~117 099), source
files +51 (259 — monolith refactor accounts for almost all of it),
issue dirs +23 (688), 53 commits, no milestone churn, no bench
refresh (`6a6950a` now 121 commits stale → R6a-stale-5; M41 actor
spawning still the gating event). Per-game NIF parse rates
unchanged in the matrix because no fresh corpus sweep ran;
`#721` / `#722` / `#727` predict ~3 500 fewer demotions across
FO4 / FO76 / SF Meshes archives once `BYROREDUX_REGEN_BASELINES=1`
runs locally.

---

## Session 21 — "Starship Troopers": RT shader bug-bash + AS sync hardening  (2026-04-26, 333b79e..f41912e)

Pure audit-bundle closeout on top of `AUDIT_RENDERER_2026-04-25.md`
filed at commit `20b8ef0`. No milestone churn — every commit pays
down a CRITICAL / HIGH or a MEDIUM/LOW finding the post-M29 audit
pass surfaced. The signal: a clutch of latent ray-query mathematical
errors (grazing-angle reflections, empty-instance TLAS UPDATE,
mis-sized GI tMin), AS scratch hazards exposed by M29's per-frame
skinned refit, and lifecycle gaps in `Texture` / `GpuBuffer` Drop
that release builds silently leaked through. Audit-finding hygiene
also closed out two stale-premise findings (`#689`, `#684`).

- **RT shader correctness** — `#545` (NiFlipController parser →
  TextureFlipChannel emission), `#640` (caustic_splat ray flags +
  shader/CPU RT-enable gates), `#666` (fog_near clamp at scene-buffer
  upload), `#668` (reflection ray V-aligned `N_view` flip in lockstep
  with the glass-IOR path), `#669` (GI ray `tMin` 0.5 → 0.05 to match
  bias), `#670` (caustic origin bias along light-facing normal with
  non-zero tMin).
- **Acceleration structure hardening** — `#642` (per-frame skinned
  BLAS refit emits AS_WRITE→AS_WRITE serialise barrier between
  iterations), `#657` (`decide_use_update` empty-list short-circuit
  + regression test), `#658` (single-shot `build_blas` declares
  `ALLOW_COMPACTION` in lockstep with the batched path), `#659`
  (runtime assert on `minAccelerationStructureScratchOffsetAlignment`),
  `#660` (TLAS BUILD-vs-UPDATE address scratch amortized via swap
  with `tlas.last_blas_addresses`).
- **Sync hardening** — `#653` (SVGF + TAA post-dispatch dst-stage
  widened to `FRAGMENT | COMPUTE` so next-frame compute reads see
  the right barrier without depending on the per-frame fence).
- **Compute pipeline polish** — `#652` (`cluster_cull.comp`
  parallelised to 32-thread workgroups, ~32× compute occupancy on
  populated exteriors), `#662` (`SkinPushConstants` trimmed
  16 → 12 B by dropping the decorative `_pad`), `#663` (UI overlay
  static-vs-dynamic-state invariant codified via
  `pub const UI_PIPELINE_DYNAMIC_STATES` + a `const_assert` at the
  call site).
- **Resource lifecycle** — `#656` (Texture + GpuBuffer Drop now
  self-clean using stashed device + allocator handles instead of
  silently leaking VkImage/VkBuffer + the gpu_allocator slab in
  release builds).
- **Audit-finding hygiene** — `#684` (per-game parse-rate claim
  refreshed against a fresh 7-game integration sweep at `0681fc7`:
  Oblivion 95.21%, FO4 96.46%, recover=100% framing replaces the
  stale "100% across 177 286 NIFs"), `#689` (NiSequenceStreamHelper
  marked vanilla-unused — 0 of 47 934 vanilla NIFs use it; the
  audit's missing-importer-path concern was the wrong tree).
- **Doc tracking** — `9820f28` committed 4 audit reports + ~70
  curated `ISSUE.md` / json dumps under `.claude/issues/`, `549a5f7`
  refreshed `docs/engine/*.md` against sessions 13-20 reality
  (M29 GPU skinning, NiFlipController, scratch barrier,
  AnimatedColor split, BLAS budget, GI tMin).

Net: tests +3 (1273), LOC +785 non-test (108 815), 19 commits, no
milestone churn, no bench refresh (R6a-stale-3 → R6a-stale-4 — 65
commits stale; M41 actor spawning is still the gating event).

---

## Session 20 — "The Skin I Live In": M29 GPU pre-skinning end-to-end + audit closeout  (2026-04-25, 6e70751..b8834cc)

11-commit session anchored on M29: discovered the existing CPU
skinning chain works end-to-end on real game content (`f60e27c`
reframed M29 from "compute-shader bone-palette eval" to "skinning
chain verified"), then shipped a separate compute-shader arc focused
on RT correctness — animated NPCs were going to cast bind-pose
shadows / reflections / GI because the BLAS is built once at upload
time. The fix is per-skinned-entity BLAS keyed on `EntityId`, refit
each frame against a `SkinComputePipeline` output buffer. M41 NPC
spawning now has a working skin chain to consume; Phase 3 (raster
reads pre-skinned vertices) deferred behind the M41 stability gate.

- **M29 GPU pre-skinning + per-entity BLAS refit (3 commits)** —
  `de1ea1f` Phase 1: pipeline + `SkinSlot` + descriptor set layout +
  pool, no live dispatch. `1ae235b` Phase 1.5+2: per-frame compute
  dispatch + sync first-sight BLAS BUILD + per-frame UPDATE refit +
  TLAS build relocated after the skin chain for zero-lag RT. New
  `skin_vertices.comp` mirrors `triangle.vert:147-204`'s weighted-
  bone-matrix-sum into 21-float Vertex output. `AccelerationManager`
  gains `skinned_blas: HashMap<EntityId, BlasEntry>` with
  `ALLOW_UPDATE | PREFER_FAST_BUILD` so refit-in-place is legal each
  frame; `build_tlas` learns the per-entity override on
  `bone_offset != 0`. `b8834cc` Phase 3 deferred to **M29.3** in
  Tier 5 — gated on M41 NPC rollout proving the compute + refit
  chain stable on visible animated content; raster's well-tested
  inline-skinning stays the source of truth for now.

- **#638 SSE skin payload surfaced from `SseSkinGlobalBuffer`**
  (`156290e`) — pre-fix `decode_sse_packed_buffer` skipped the
  12-byte VF_SKINNED block because the comment claimed
  `extract_skin_bs_tri_shape` recovered it elsewhere. That elsewhere
  read `shape.bone_weights` which is empty when geometry lives in
  the global buffer — the canonical state for Skyrim SE NPC bodies.
  Every vertex imported with zero weights, hit the rigid fallback,
  would render in bind pose once M41 lands. `decode_sse_packed_buffer`
  now surfaces weights + partition-local indices into
  `DecodedPackedBuffer`; `extract_skin_bs_tri_shape` falls back to
  the global-buffer payload when inline arrays are empty.
  `skinning_e2e.rs` flipped its soft-flag from `eprintln + return`
  to `assert!(!is_empty)`. Without this fix M29's GPU pre-skinning
  would produce zero-weight vertices on every Skyrim NPC.

- **ESM coverage gaps closed (2 commits)** — `9e9aeef` #519 lifts
  the AVIF top-level GRUP out of the catch-all skip in `parse_esm`;
  64 actor-value definitions on FalloutNV.esm now resolve, unblocking
  every NPC `skill_bonuses` / BOOK skill-book / ~300 AVIF-keyed
  condition predicate that was dangling. `3d8ec7d` #631 adds the
  dedicated `extract_dial_with_info` walker for the DIAL Topic
  Children sub-GRUP (`group_type == 7`) that the generic walker
  silently skipped — **23,247 INFO records surfaced** on FalloutNV.esm
  (out of 18,215 DIAL records, 9,493 with non-empty INFOs); pre-fix
  every `DialRecord.infos` was empty.

- **Renderer correctness (3 commits)** — `7f28aea` #628 sources the
  cluster grid's far plane from CLMT fog_far (`screen.w`) at runtime
  with a 10000-floor / 50000-fallback rather than hardcoding 10000;
  FNV exterior weather pushes fog to 30K-80K and every light past
  10000 was silently culled from the per-cluster list. `19e7115`
  #619 per-variant gates the `BSLightingShaderProperty` payload pack
  in `build_render_data` so non-active material kinds skip the 9
  Option chains entirely (~99% of a typical cell hits the new fast
  path). `aba1246` #623 documents the FO76 type-12 EyeEnvmap
  catch-all against nif.xml line ranges + adds a debug_assert
  pinning the `multi_layer_envmap_strength` ↔ `hair_tint` vec4-share
  mutual-exclusion invariant.

- **BSA hygiene (1 bundled commit)** — `5cb5336` Fix #593 + #595:
  synthesized DDS_HEADER_DXT10 `arraySize` is now 6 for cubemaps and
  1 for non-cubemaps (was hardcoded to 1, rejected by DXGI loaders);
  stale `0x0800 = cubemap?` comment in `read_dx10_records` rewritten
  to name the verified bit (0).

Net: tests +14 (1256 → **1270**), LOC +2 315 non-test (108 030
total), +1 source file (`crates/renderer/src/vulkan/skin_compute.rs`).
Bench-of-record `6a6950a` now 45 commits stale (was 33 at S19 close);
no functional movement expected on Prospector — no NPCs spawn so
M29's compute chain is dormant, and the cluster_cull FAR change is
an interior-bench no-op.

---

## Session 19 — "Pleasantville": Audit bundle closeout: parser correctness + RGBA pipeline + mem.frag visibility  (2026-04-25, a2a3fcd..79c81b9)

A 25-commit bug-bash burning through audit findings #221 / #404 / #435 /
#503 / #559 / #565 / #569 / #576 / #580 / #581 / #590 / #592 / #604 /
#605 / #611 / #612 / #613 / #614 / #615 / #617 / #618 / #626 / #627 /
#632 / #633 — most LOW/MEDIUM, one HIGH (#559) and one whole-pipeline
change (#221). Two issues self-deferred (#351 tangents, #520 PERK
entry points), one was already fixed under another number (#46 → #238).
The session closes Skyrim SE skinning end-to-end, lands a real per-block
GPU memory fragmentation reporter, and pushes `NiMaterialProperty`
diffuse + ambient through to the fragment shader as a 320→352 B
`GpuInstance` growth touching all four shaders in the Shader Struct Sync
chain.

- **NIF parser correctness (12)** — `NiLookAtInterpolator` static pose
  surfaced as a translation channel (#604, `ac30826`); `NiPathInterpolator`'s
  `NiPosData` keys reach the same channel (#605, `44ab041`); `NiPSysData`
  particle-info array gated on pre-BS202 (#581, `4bdccca`);
  per-vertex alpha preserved end-to-end as RGBA, not RGB (#618, `9ebb7ea`);
  `NiStringsExtraData` switched to `SizedString` (#615, `7b7dadc`);
  `parse_nif` root selector now recognises every `NiNode` subclass —
  BSTreeNode, NiSwitchNode, BSMultiBoundNode, NiBillboardNode,
  BSBlastNode, BSDamageStage, BSFadeNode, NiBSPNode, BSOrderedNode,
  BSValueNode, BSDebrisNode (#611, `8d09b97`); new `BSBoneLODExtraData`
  parser restores Skyrim Meshes0 to 100% clean parse (#614, `782b723`);
  `bhkBreakableConstraint` reads its trailer on FNV/FO3 too (#633,
  `d17f8d9`); SSE skinned `BsTriShape` reconstructs from `NiSkinPartition`
  global buffer — Skyrim NPCs / dragons now render geometry (#559,
  `b6e0779`); partition-aware bone-index remap so multi-partition skins
  pick the correct global bone per vertex (#613, `8f9584e`);
  `BSSubIndexTriShape` structured-decode replaces the wholesale
  `block_size` skip — segment table + sub-segments + .ssf filename now
  recovered (#404, `92e5e93`); recovery-path warnings aggregated into
  per-NIF summary lines so Skyrim Meshes0 sweep drops from thousands of
  warnings to ~133 (#565, `a2bc079`).

- **End-to-end material pipeline (3)** — `NiTexturingProperty` UV
  transform survives a preceding `NiMaterialProperty` via a new
  orthogonal `has_uv_transform` flag (#435, `006fdde`); FO4 Material Swap
  (`MSWP`) records parse with substitution table + texture overrides
  (#590 first slice, `98f497e`); `NiMaterialProperty.diffuse` + `.ambient`
  plumbed end-to-end — `MaterialInfo` → `ImportedMesh` → `Material` ECS
  component → `DrawCommand` → `GpuInstance` (320→352 B, 2 appended vec4
  slots) → `triangle.frag` (`albedo *= diffuseRGB` + `ambient *= ambientRGB`),
  with the Shader Struct Sync mirror across `triangle.vert` /
  `ui.vert` / `caustic_splat.comp` and SPIR-V regen (#221, `79c81b9`).

- **ESM / cell streaming leaks (3)** — `SkyParamsRes` textures dropped
  + cell-state Resources cleared on unload (#626, `cd55e4f`); terrain
  splat-layer texture refcounts released on cell unload (#627, `a3eb4c4`);
  ESM-fallback `LightSource` now fires for zero-color NIF placeholders
  so Megaton lanterns aren't dark (#632, `971c694`).

- **Renderer / shader hygiene (5)** — FO76 `SkinTint` material_kind
  remapped so `triangle.frag`'s ladder branches dispatch correctly
  (#612, `1a09347`); `fo4_slsf1` / `fo4_slsf2` arrays consumed in
  production with compile-time bit-equivalence guards proving FO4 +
  Skyrim flag bit semantics match where they should (#592, `d2dbecf`);
  rasterization pipelines retained on format-stable swapchain resize —
  no needless `vkDestroyPipeline` on every window-size event (#576,
  `2bbc0a0`); SAFE-21 unsafe-block comment rewritten to name the real
  invariant (#580, `3c05ec8`); `mem.frag` console command + per-block
  fragmentation reporter (`largest_free / total_free` ratio with < 0.5
  WARN threshold) — gpu-allocator's first-fit-within-block strategy now
  has visibility (#503, `2a655e1`).

- **Test infrastructure (2)** — Synthetic v105 BSA fixtures land for CI-
  side coverage of the LZ4 frame path (#617, `1bbbcb2`); gated regression
  sweep for Skyrim SE BSA v105 (#569, `606137d`).

Net: tests +67 (1189 → **1256**), LOC +5 215 non-test (105 715 total),
+3 source files. `GpuInstance` stride 320 → 352 B (#221). Bench-of-record
`6a6950a` now 33 commits stale (just past the 30-commit threshold) — flagged
under Known Issues `R6a-stale-2`; refresh deferred to next session.

---

## Session 18 — "The Three Musketeers": Risk-reducer triple: R3 + R6 + R7 plus the parser fixes they surfaced  (2026-04-24, 4293c51..a9c7bc9)

An eight-commit session organised around the prevention-tooling track:
each of the three closed risk-reducers added a piece of telemetry
that turned a previously-invisible problem class into something with
a name and a count, and the two NIF parser fixes that landed mid-
session were directly off the histogram R3 produced. Closes the loop
end-to-end — ship the gate, ship the data it needs, regenerate the
baselines so future regressions auto-trip without operator vigilance.

- **R3 — per-block parsed/unknown histogram + CI baseline gate**
  (`6a6950a`, `a9c7bc9`). 100% file-level parse rate hides per-parser
  regressions: the recovery path inserts `NiUnknown` keyed on the
  original advertised type and the file rate stays green while
  geometry silently disappears. New per-block `parsed`/`unknown`
  attribution (downcasts each `NiUnknown` to read the preserved
  `type_name`), `--tsv` and `--unknown-only` flags on `nif_stats`,
  `PerBlockHistogram` + `compare_histograms` test infrastructure,
  and a new opt-in `per_block_baselines.rs` integration test with
  `BYROREDUX_REGEN_BASELINES=1` capture mode. End-of-session: TSVs
  for all 7 games checked in (`crates/nif/tests/data/per_block_baselines/*.tsv`)
  — Oblivion 98 types / FO3 91 / FNV 91 / Skyrim SE 83 / FO4 67 /
  FO76 65 / Starfield 24. Validate path now asserts every game's
  `unknown` count never grows and `parsed` count never shrinks
  against the checked-in TSVs.

- **R3-driven parser fixes — 114 instances recovered across 4 games**
  (`88f58b5`, `7548e64`). `NiBSBoneLODController` was reading the
  shape-group tail unconditionally and over-consuming 4+ bytes past
  the body on every Bethesda game past Oblivion; nif.xml gates those
  fields on `vercond="#NISTREAM#"` (`#BSVER# #EQ# 0`) — present only
  on Morrowind / Oblivion / pure-Niflib content. Wrapping the tail
  in `if stream.bsver() == 0` recovered 91 instances (FNV 34 + FO3 19
  + Skyrim SE 3 + Oblivion 35 unchanged via the bsver=0 path).
  `NiLookAtInterpolator` had no dispatch entry at all; new parser in
  `interpolator.rs` with `look_at_flags::{LOOK_FLIP, LOOK_Y_AXIS,
  LOOK_Z_AXIS}` u16 constants (no bitflags dep, mirrors
  `shader_flags.rs` style). Recovered 23 instances (FNV 18 +
  Skyrim SE 5). FNV reaches **100% clean parse for the first time**
  (14 881/14 881, truncated 0 → was 6 after just the BoneLOD fix
  because the remaining 6 were NiLookAt chain failures).

- **R6 — `ctx.scratch` console command + ScratchTelemetry resource**
  (`61fe6e1`). `VulkanContext` holds five persistent `Vec` scratches
  whose capacity grows with `Vec::reserve` driven by outlier frames;
  pre-fix M40 cell streaming would have grown them unbounded with
  zero observability. `ScratchRow` (name, len, capacity, elem_size)
  + `ScratchTelemetry` resource refreshed each frame from
  `VulkanContext::fill_scratch_telemetry`; `ctx.scratch` console
  command surfaces per-Vec `bytes_used` / `wasted`. Prospector
  baseline: 337 KB total across 5 scratches, 320 B wasted (essentially
  right-sized; `gpu_instances_scratch` 773/774 is the only non-zero
  waste row).

- **R6a-stale — bench-of-record refreshed at `6a6950a`** (`7313823`).
  42 commits since `e6e8091`. New three-bench run on RTX 4070 Ti:
  Prospector 172.6 FPS / 5.79 ms (was 192.8 / 5.19 — slide is
  compositor jitter, fence_ms unchanged at 4.34, brd_ms unchanged at
  0.86); Skyrim Whiterun 253.3 FPS / 3.95 ms at **1 932 entities (up
  53% from 1 258)** while FPS still improved — more REFRs land per
  cell now without perf cost; FO4 MedTek 92.5 FPS / 10.82 ms at
  unchanged 7 434 entities. Worth a future bisect to identify which
  commit expanded Skyrim REFR coverage; not a regression either way.

- **R7 — scheduler access declarations + `sys.accesses` console
  command** (`b362e88`). Per-storage RwLock + lock_tracker handle
  correctness already; what they don't give is a static answer to
  "which systems serialise on storage X?" before M27 turns parallel
  dispatch on. New `Access` builder
  (`Access::new().reads::<T>().writes::<U>().reads_resource::<R>()`),
  optional `System::access() -> Option<Access>` (default `None` so
  closures stay undeclared), `Scheduler::add_to_with_access` for
  registration-side overrides, `access_report()` per-stage
  `None` / `Conflict { pairs }` / `Unknown` analysis snapshotted as
  `SchedulerAccessReport` resource. `sys.accesses` console command
  surfaces it. Three exemplar systems migrated (`fly_camera_system`,
  `spin_system`, `log_stats_system`); 9 of 12 still undeclared,
  showing as Unknown pairs. M27 can flip on with diagnosable
  contention — every Unknown pair becomes a concrete to-do.

- **BA2 cap bump for FO76 vanilla** (`4a2b820`). Surfaced by the R3
  baseline regen pass: `MAX_CHUNK_BYTES = 256 MB` rejected
  `SeventySix - Meshes.ba2` because it ships a genuine 325 MB packed
  mesh entry. The cap's docstring claim "vanilla GNRL records are
  under 8 MB" was wrong for FO76. Bumped to 1 GB (still rejects
  u32::MAX cleanly, ~3× headroom over the FO76 ceiling). Side
  finding: the `Fallout 76 100% (58 469)` claim in ROADMAP was stale
  — `open_mesh_archive` returns `None` on archive-open failure and
  the per-game integration test silently passed without doing any
  work. Cap bump unblocks both the baseline regen and any future
  parse-rate sweep on the same data.

Net: tests +37 (1 152 → **1 189**), LOC +1 665 non-test (100 465
total), +1 source file (`crates/core/src/ecs/access.rs`). Three
risk-reducers closed (R3, R6, R7); FNV reaches 100% clean parse;
R3 baselines locked across 7 games. Bench-of-record refreshed
(7 commits stale at session close — well inside the 30-commit
freshness threshold).

---

## Session 17 — "As Good as It Gets": Audit bundle #572–603 closeout: FO4 consumers + NIF coverage + renderer hygiene  (2026-04-24, cd959cf..e4cf68b)

An 18-commit bug-bash against the post-session-15 audit sweep
(`AUDIT_FO4_2026-04-23`, `AUDIT_RENDERER_2026-04-22`,
`AUDIT_SAFETY_2026-04-23`) plus a handful of cross-cutting older
issues that had stale premises retired. The session started by seeding
32 issue dirs (#572–603) and the three audit reports as durable
artifacts, then worked through the highest-signal consumer-side gaps —
FO4 texture / SCOL / PKIN REFRs rendering empty, BGSM scalars silently
dropped, Skyrim items landing in `EsmIndex` with three-byte garbage
names — before draining the remaining NIF dispatch misses and one
spec-violation descriptor-write race.

- **FO4 ESM consumer wiring** — five FO4 records had parsers but no
  cell-loader follow-through, so vanilla Fallout 4 interiors rendered
  conspicuously wrong: #583 `merge_bgsm_into_mesh` forwards the BGSM /
  BGEM scalar suite (emissive / specular / smoothness / material
  alpha / UV / two_sided / decal / alpha_test) via per-field override
  flags, not just the six `Option<String>` texture slots; #584 REFR
  `XATO` / `XTNM` / `XTXR` / `XEMI` parse + `RefrTextureOverlay` that
  shadows `ImportedMesh` texture reads at spawn time with per-slot
  precedence (XATO/XTNM merge first-non-empty, XTXR later-wins);
  #585 `expand_scol_placements` fans SCOL REFRs into synthetic
  children when `statics[base].model_path` is empty (mod-added SCOL or
  previsibine bypass); #589 `parse_pkin` + `expand_pkin_placements`
  for pack-in bundles (872 vanilla records were silently dropping
  their CNAM content lists); #602 LIGH `XPWR` power-circuit FormID
  captured onto `LightData` as pre-work for the settlement-circuit
  ECS system.

- **NIF dispatch coverage** — #394 closed the last four
  Oblivion-unskippable types (`NiPathInterpolator`,
  `NiFlipController`, `NiBsBoneLodController`, `BhkMultiSphereShape`)
  with byte-exact `stream.position() == bytes.len()` guards since
  Oblivion has no `block_sizes` table for recovery; #557 parsed six
  rare Havok tail types (`BhkAabbPhantom`, `BhkLiquidAction`,
  `BhkPCollisionObject`, `BhkConvexListShape`, `BhkBreakableConstraint`,
  `BhkOrientHingedBodyAction`) draining the NIF-12 unknown bucket
  across all four pre-FO4 games; #336 declared `VF_UVS_2` /
  `VF_LAND_DATA` constants to match nif.xml's 11-bit vertex-attribute
  mask (decoding deferred per no-guessing policy — no consumer to
  validate against); #338 added a crate-independent
  `AnimationController` (`SparseSetStorage` component + catalog +
  transition matrix + `apply_pending_transition`) closing the AR-09
  glue gap between the KFM parser and `AnimationStack`.

- **Renderer / Vulkan correctness** — #92 closed a spec violation
  (`VUID-vkUpdateDescriptorSets-None-03047`): `update_rgba` /
  `drop_texture` / `write_texture_to_all_sets` used to synchronously
  rewrite every bindless descriptor set including any in-flight one.
  New per-slot `pending_set_writes` queue drained from `begin_frame`
  after fence-wait, so non-current slots get their writes deferred
  until safe. #578 dropped the baked `viewports` / `scissors` arrays
  on four `PipelineViewportStateCreateInfo` sites — every one of our
  pipelines already declared the state dynamic and set it per-frame
  via `cmd_set_viewport` / `cmd_set_scissor`, so the static arrays
  were ignored-but-misleading dead code. #594 split DDS header
  emission: uncompressed formats (DXGI 28/29/87/91/56/61) now emit
  `DDSD_PITCH` with `width * bpp`, block-compressed keep
  `DDSD_LINEARSIZE`; the old "always-LINEARSIZE" was rejected by
  strict validators (texconv, DirectXTex). #577 corrected three stale
  `GpuInstance` doc sites from 192 B to 320 B (the size grew via #492
  +32 B UV/material_alpha and #562 +96 B Skyrim+ BSLightingShader
  variant payloads).

- **Safety hardening** — #586 mirrored the NIF #388 pattern onto BSA +
  BA2: new `crates/bsa/src/safety.rs` with `MAX_ENTRY_COUNT = 10M` and
  `MAX_CHUNK_BYTES = 256 MB` checked at every allocation-from-header
  site (`file_count`, `folder_count`, per-folder `count`, GNRL
  packed/unpacked, DX10 chunk packed/unpacked, compressed
  `original_size`). Prevents `u32::MAX`-header DoS on malformed or
  hostile archives. #597 added a `warn!` on BA2 DX10 `num_mips = 0`
  and documented the intentional `.max(1)` clamp in `build_dds_header`
  (operator signal, not a correctness fix — vanilla FO4 never trips
  it but third-party repackers occasionally do).

- **ESM correctness** — #348 detected the Skyrim TES4 `Localized`
  flag (`0x80`) and routed FULL / DESC at ~25 sites through a new
  `read_lstring_or_zstring` helper that returns
  `"<lstring 0xNNNNNNNN>"` for 4-byte `.STRINGS` refs instead of
  3-char UTF-8 garbage; thread-local `CURRENT_PLUGIN_LOCALIZED`
  toggled per-plugin so a non-localized plugin can't inherit stale
  state. Real `.STRINGS` loader deferred (multi-week scope).
  #537 fixed Oblivion cells fogging to solid color a few units from
  the camera: HNAM had been decoded as `[day_near, day_far,
  night_near, night_far]`, but the real Oblivion HNAM is 14 × f32 of
  HDR eye-adaptation / sunlight-dimmer tuning per UESP; FNAM remains
  the authoritative fog source for every game (#536's FNV/FO3
  finding now inherits). #380 routed the XCLL directional-light
  rotation through the shared `euler_zup_to_quat_yup` helper that
  REFR placement has used since day one — the inlined astronomical
  azimuth/elevation formula on the XCLL branch didn't match Gamebryo's
  CW-positive convention (memoized in `gamebryo_cw_rotation`).

- **Audit seeding** — `66f9fae` landed 32 issue dirs (#572–603) plus
  the three audit reports under `docs/audits/`: a 30-finding FO4
  consumer sweep, a 20-finding renderer sweep, and a 12-finding
  safety sweep.

Net: tests +81 (1 071 → **1 152**), LOC +4 526 non-test (98 826
total), 3 new source files. Eighteen audit issues closed, no new
child issues opened. Bench-of-record unchanged (192.8 FPS / 5.19 ms
at `e6e8091`, **42 commits stale — crosses the 30-commit threshold**,
flagged in Known Issues pending a re-bench session.)

---

## Session 16 — "Sherlock Holmes": NIF audit 2026-04-22 closeout: dispatch coverage + Oblivion bisect + ESM REFR/TXST expansion  (2026-04-23, 634929b..e0791b4)

A 14-issue bug-bash against `AUDIT_NIF_2026-04-22`'s dispatch-coverage
dimension plus two cross-cutting ESM fixes from the concurrent FO4
audit. The audit premise for most NIF findings was simple: a block
type name was in vanilla content but absent from `parse_block`'s match
arms, so every occurrence degraded to `NiUnknown` and silently lost
its data. The session wire-fixed all of them against nif.xml, with a
consistent discriminator-on-struct pattern for the wire-aliased cases.

- **Oblivion NiUnknown bisect (#554 → #581, #582)** — The audit framed
  NIF-09 as "32 distinct types fall into NiUnknown, bisect per type".
  Byte-level walk of 9 representative NIFs (`trace_block` + raw hex)
  collapsed that to **two upstream drift sources**, not 32: (1) for
  ~80 % of the pool, `NiPSysData` on pre-BS202 Bethesda streams omits
  the `Particle Info` array per nif.xml line 4030 — proven by a
  482-byte stream gap matching 15×28-byte NiParticleInfo + the
  inherited Rotation Speeds array in `landscapewaterfall02.nif`;
  (2) residual ~60-block animation-controller drift in non-particle
  NIFs (`obliviongate_forming.nif`, `dustcloudhorizontal01.nif`).
  Filed as child issues #581 (fix) and #582 (residual triage). Added
  three reusable bisect tools: `locate_unknowns`, `recovery_trace`,
  `dump_nif` (`a426ead`).

- **NIF wire-type dispatch coverage** — Each variant below preserves
  its RTTI via either a dedicated struct or a kind-enum discriminator
  on the shared struct, so `block_type_name()` reports the original
  subclass for downstream importers:
  - **#560 `BsTriShapeKind`** — `{ Plain, LOD { lod0, lod1, lod2 },
    MeshLOD, SubIndex, Dynamic }` on `BsTriShape`. `parse_lod` now
    preserves the three u32 LOD cutoffs (previously discarded);
    dispatcher splits `BSMeshLODTriShape` vs `BSLODTriShape` and
    uses `with_kind()` to override for the types that share a parser.
    Unblocks #404 segmentation parsing.
  - **#547 `NiAdditionalGeometryData` + `BSPackedAdditionalGeometryData`**
    — per-vertex tangent/bitangent/blend-weight channels. FNV 2 308 →
    0, FO3 1 731 → 0; total NiUnknown reduction: FNV −52 %, FO3 −57 %.
  - **#546 `bhkRigidBody` on Skyrim LE/SE** — three compounding
    root causes on `bsver 83..130`: missing 20-byte `bhkRigidBodyCInfo2010`
    prefix; `deactivator_type` hardcoded to 0 (contradicting nif.xml
    line 2844); 12-byte `Unused 04` trailer left unread. Skyrim SE
    Meshes0: bhkRigidBody 9 772 → 0, bhkRigidBodyT 3 094 → 0 (total
    SE NiUnknown −58 %).
  - **#548 `NiBoolTimelineInterpolator`** — `BoolInterpolatorKind {
    Plain, Timeline }` on `NiBoolInterpolator`. Audit premise that
    a `TimeBool100` field existed was contradicted by nif.xml line
    3287 (no extra fields). SE 6 796 → 0, FNV 1 118 → 0, FO3 536 → 0.
  - **#553 `NiFloatExtraData` / `NiFloatsExtraData` /
    `NiFloatExtraDataController`** — float metadata tags (FOV
    multipliers, wetness levels) + their animator. SE 1 312+180 → 0;
    total SE NiUnknown 1 626 → 134 (−92 %).
  - **#433 `Ni*LightController` family** — dedicated struct for
    `NiLightColorController` (preserves `target_color: u16` that the
    issue's matched-arm approach would have elided) + shared
    `NiLightFloatController { type_name, base }` for Dimmer / Intensity
    / Radius.
  - **#551 `bhkBlendController`** — inherits `NiTimeController` + u32
    `keys` (NOT `NiSingleInterpController` as the issue suggested).
    FNV 845 → 0, FO3 582 → 0.
  - **#552 `BSNiAlphaPropertyTestRefController`** — newtype around
    `NiSingleInterpController` (avoids the existing matched-arm
    RTTI-erasure pattern). SE 751 → 0.
  - **#550 `SkyShaderProperty`** — dedicated parser (was aliased to
    `BSShaderPPLighting`, over-reading 20+ bytes). nif.xml line 6335
    had two fields (File Name + Sky Object Type); the audit's "4 scroll
    vectors" claim was inaccurate. Recurring stderr warning bucket
    cleared on FNV + FO3 corpora.

- **ESM record expansion (FO4 audit overflow)** — Two long-standing
  coverage gaps in REFR/TXST:
  - **#406 `TXST.MNAM`** — BGSM material path. 139 of 379 vanilla
    `Fallout4.esm` TXST records (37 %) are MNAM-only with no TX00
    and were silently dropped by the `if set != default()` guard.
    `TextureSet.material_path: Option<String>` field added; BGSM
    parser resolution tracked as a separate issue.
  - **#412 `REFR` sub-records** — added `teleport: Option<TeleportDest>`
    (XTEL), `primitive: Option<PrimitiveBounds>` (XPRM),
    `linked_refs: Vec<LinkedRef>` (XLKR), `rooms: Vec<u32>` (XRMR),
    `portals: Vec<PortalLink>` (XPOD), `radius_override: Option<f32>`
    (XRDS) to `PlacedRef`. Live FO4: 538 doors + 14 279 triggers +
    9 257 linked refs + 36 559 light-radius overrides were previously
    dropped on the floor. Companion to the closed #349 (XESP).
    XRMR count clamped against payload bytes so corrupt counts can't
    over-read.

- **Renderer sync hardening (#572)** — Composite render pass `dep_in`
  `src_stage_mask` extended from `COLOR_ATTACHMENT_OUTPUT` to also
  cover `COMPUTE_SHADER` (SVGF / TAA / caustic / SSAO producers).
  Defense-in-depth: every upstream compute pass already emits its own
  explicit pipeline barrier, so validation never fired — closes the
  gap for any future compute pass that would rely on the render-pass
  dependency instead.

- **Docs staleness (#567)** — Single-mesh sweetroll FPS figure of
  1615 was pre-M31 (perf bundle #279 landed ~2× speedup). Updated
  ROADMAP:30 and `.claude/commands/audit-skyrim.md` to date-stamped
  `~3000-5000 FPS (2026-04-22, RTX 4070 Ti @ 1280×720)` per the
  project's existing convention. Dim-5 checklist uses `≥3000 FPS`
  as the defensible floor so future audits don't need to re-stamp
  on every driver drift.

- **Prior-session #558 pickup** — `3a8acde` landed four NIF-13 tail
  block parsers (`BSRefractionFirePeriodController` + 3 others) at
  the session boundary; folded into the same audit-bundle theme.

Net: tests +33 (1038 → **1 071**), LOC +2 385 non-test (94 285
total). Thirteen audit issues closed, two child issues opened
(#581, #582). Bench-of-record unchanged (192.8 FPS / 5.19 ms at
`e6e8091`, 23 commits stale — under the 30-commit threshold).

---

## Session 15 — "Field of Dreams": Bench infrastructure, multi-game validation, sky completion  (2026-04-23, e6e8091..707b718)

Driven by two findings that surfaced back-to-back: the bench framework
had been measuring GPU submit time rather than wall-clock frame time, so
every FPS number since `bee6d48` was meaningless; and a sweep of the
active roadmap revealed that M32.5, M34, and parts of PERF-1 were already
complete but never formally closed. The session fixed the bench, profiled
the real bottleneck, validated Skyrim SE and FO4 cells end-to-end, and
shipped the remaining M33.1 sky work.

- **Bench methodology (PERF-1 phases 1–2)** — `--bench-frames` was
  counting `about_to_wait` ticks (winit event-loop callbacks), not rendered
  frames. On a composited desktop this inflated reported FPS ~5×
  (`e6e8091`). Fixed by moving `bench_frames_count` into `RedrawRequested`
  after `draw_frame` succeeds. Added `FrameTimings` struct with five
  sub-phases: `fence_wait`, `tlas_build`, `ssbo_build`, `cmd_record`,
  `submit_present` (`b7deb4c`). Prospector Saloon result:
  `wall_fps=192.8  wall_ms=5.19  fence=4.28ms (76%)`. Finding: **GPU-bound**
  on RT glass (bottles). CPU work is 0.87ms of 5.19ms total — optimising
  the CPU path would yield < 15% headroom. Also fixed the untracked
  per-frame `Vec::collect()` in `indirect_draws` → `indirect_draws_scratch`
  on `VulkanContext`.

- **Multi-game cell loader (M32.5)** — Validated Skyrim SE and FO4 interior
  cells against the existing cell loader with zero code changes. Skyrim SE
  WhiterunBanneredMare: 1258 entities @ 237 FPS. FO4 MedTekResearch01:
  7434 entities @ 90 FPS. Session 14's infrastructure (XCLL 92-byte
  parsing, BSTriShape geometry, SCOL expansion, BA2 reader) was complete;
  M32.5 needed only a test run to confirm.

- **Sky system completion (M33.1)** — Cloud layers 2 and 3 (WTHR ANAM/BNAM)
  added to the full pipeline: `CompositeParams` UBO gains `cloud_params_2/3`,
  `composite.frag` samples them with the same horizon-fade + UV-projection
  pattern as layers 0/1 (tile scales 0.25/0.30). Weather fade transitions
  via `WeatherTransitionRes`: `weather_system` blends post-TOD-sample colors
  by `t = elapsed/duration` (8 s default). On completion the resource is
  parked dormant (`duration = ∞`) rather than removed, avoiding the
  `&mut World` requirement from a `&World` system.

- **Roadmap housekeeping** — R6a closed (bench re-run with honest numbers);
  PERF-1 updated (GPU-bound finding, CPU path not the bottleneck); M32.5
  closed; M33.1 closed; M34 audited and closed (per-frame sun arc, TOD
  ambient/fog/directional, and interior fill split at `render.rs:782` +
  `triangle.frag:1321` were complete from prior sessions).

Net: tests unchanged at 1038. LOC +470 total (M33.1 implementation).
Bench-of-record: Prospector 192.8 FPS / 5.19 ms at `e6e8091` (wall-clock).

---

## Session 14 — "Cloud Atlas": M33 cloud layer 1 + RT glass  (2026-04-22, 1622d61..f7f2819)

M33 sky & atmosphere had one open piece: cloud layer 1 (CNAM) was parsed
but not yet wired into the render path. Closing that gap finished M33
proper. With the milestone done, the session pivoted to RT glass — a
self-contained feature chain covering refraction geometry, Fresnel-path
specular with a blurred world sample, IGN roughness spread, and the ray
budget SSBO that gates Phase-3 glass quality without blowing frame budget.

- **M33 completion** — CNAM cloud layer 1 wired through ECS + renderer
  structs + `CompositeParams` UBO + composite shader (`1622d61`,
  `5d6e0e7`). M33 known-issue entry closed and moved to Completed
  Milestones; M33.1 (weather transitions + layers 2/3) promoted as
  follow-up (`d5db683`).
- **RT glass — geometry & shading** — refraction ray fires along the
  geometric normal (not shading normal) with IGN-sampled roughness spread
  (`f5605af`); Fresnel path blurs the refracted world sample and adds
  smooth specular (`849bccc`); mip-4 bulk-colour fill eliminates the
  ribbing artefact on all glass tiers (`f7f2819`).
- **Ray budget SSBO** — per-FIF atomic counter on binding 11 with CPU
  reset (`6f70872`); footprint-LOD ray tiers drive Phase-3 glass
  conditional quality (`c6da807`); `fragmentStoresAndAtomics` device
  feature enabled to allow SSBO atomics in the fragment stage
  (`bc9ebc7`).
- **Perf regression fix** — Tier C glass Phase-3 path caused a 29 FPS
  collapse; reverted while the ray-budget counter was plumbed, then
  re-enabled once the SSBO gating was in place (`ad88244`, `c6da807`).

Net: 924 → 1038 tests (+114). LOC ~91 300 → ~91 450 non-test.

---

## Session 13 — "The Road": FO3 / FNV / ECS audit closeout  (2026-04-21, ~25 issues)

The 2026-04 audit sweep landed at `docs/audits/AUDIT_FO3_2026-04-19.md`,
`AUDIT_FNV_2026-04-20.md`, and `AUDIT_ECS_2026-04-19.md`. Publish-then-fix
cycle drove this batch.

- **NIF parser correctness** — dedicated parsers for `WaterShaderProperty`,
  `TallGrassShaderProperty`, and `bhkSimpleShapePhantom` (`#474`, ended
  their 24-byte over-read / 8-byte trailer drop); positive XYZ rotation
  regression test for `NiTransformData` (`#436` premise was stale; safety
  net added); boundary tests pinning `num_decals` at `texture_count ==
  8/9/6/7` (`#484` — locks the `#400`/`#429` fix against future
  rewrites); `MaterialInfo.diffuse_color` cached so
  `extract_vertex_colors` stops re-walking the property list (`#438` — 3×
  scan → 1× per `NiTriShape`).
- **BSA correctness** — `genhash_file` high-word now matches BSArch
  reference (`#449` — `rolling(ext)` from 0 then `wrapping_add` to
  `stem_high`, was sequential fold). Verified against the real FNV
  `glover.nif` stored hash; ~125k validation warnings per archive open
  silenced.
- **ESM coverage** — `PACK` / `QUST` / `DIAL` / `MESG` / `PERK` / `SPEL` /
  `MGEF` stub records (`#446`, `#447`) following the `#458` pattern (EDID
  + FULL + key scalars/refs, no deep decoding). Every dangling PKID /
  SCRI / QSTI / spell-effect ref now resolves. Live FNV vanilla: PACK =
  4163, QUST = 436, DIAL = 18215, MESG = 1144, PERK = 176, SPEL = 270,
  MGEF = 289 (total 13 684 → 62 219). FO3: 20 334 → 31 101. `CLMT`
  `WLST` `chance` retyped `i32`, consumer filters negatives (`#476`).
- **ECS** — `try_resource_2_mut<A, B>` with TypeId-sorted acquisition
  preserved (`#465` — sibling of `try_resource_mut`). Transform
  propagation buffer flipped from `Vec` (LIFO/DFS) to `VecDeque`
  (FIFO/BFS) so the variable name and "BFS" doc comments are now
  accurate (`#464`).
- **Test infrastructure** — `parse_real_nifs.rs` `MIN_SUCCESS_RATE`
  raised 0.95 → 1.0 (`#487` — single-NIF vanilla regressions now fail CI
  loud); `nif_stats` exit code matches with `NIF_STATS_MIN_SUCCESS_RATE`
  env var override for modded content. New `parse_real_esm.rs` pins FNV
  total ≥ 60 000 + per-category floors for the 7 new types (`#488`).
- **Performance baselines** — Prospector Saloon re-benched headless at
  commit `bee6d48`: **avg 251.6 FPS / 3.97 ms** on RTX 4070 Ti, 1200
  entities, 777 meshes, 208 textures, 773 draws (vs the stale ROADMAP
  claims of 48 / 85 FPS + 809 entities / 199 textures). M31.5 RIS + M36
  BLAS compaction + M37 SVGF + M37.5 TAA collectively cut frametime ~5×
  while post-M18 record expansion added ~48% more entity coverage
  (`#489`).
- **Issues closed as stale** — `#411` (FO4 BGSM scope too large — split
  into `#490`–`#494`), `#436` (XYZ premise wrong — added test), `#437`
  (GameVariant enum already exists as `NifVariant` — raw bsver checks
  are deliberate per `#160`/`#323`), `#473` (caustic doesn't enter TAA
  AABB — separate-image audit misread), `#480` (truncated comment was a
  hard wrap; auditor only read one line).
- **Stale doc fix** — `composite::rebind_hdr_views` no longer claims TAA
  "isn't wired up" (`#472`); TAA shipped in M37.5 and is invoked from
  both init + resize.

Net: workspace test count 867 → 924. niftools/nifxml cloned to
`/mnt/data/src/reference/nifxml/nif.xml` for authoritative format
verification.

---

## Session 12 — "Patch Adams": Audit bundle #306–#463 closeout  (2026-04-20, 37 commits)

Renderer validation hygiene, Oblivion/FO4-era ESM coverage, and NIF
shader plumbing completeness.

- **NIF shader + texture plumbing** — BSShaderTextureSet parallax + env
  slots routed to `GpuInstance` with POM gating (`#453`);
  BSShaderPPLightingProperty and BSLightingShaderProperty read slots
  3/4/5 (`#452`); BGEM `material_path` captured on both `NiTriShape`
  and `BsTriShape` via BSEffectShaderProperty (`#434`); `ShaderTypeData`
  payload surfaced on `ImportedMesh` for both trishape variants
  (`#430`); dedicated `TileShaderProperty` parser + unified decal flags
  across properties (`#454`/`#455`); `SF_DOUBLE_SIDED` no longer
  propagates through FO3/FNV BSShader* paths (`#441`);
  `BSGeometryDataFlags` decoded on Bethesda NiGeometryData (`#440`);
  `BSShader*Controller` preserves the controlled-variable enum
  (`#350`); `NiExtraData` version gating (`#329` + `#330`);
  `NiZBufferProperty` z_test/z_write/z_function plumbed through
  extended dynamic state (`#398`); NiTexturingProperty glow/detail/gloss
  slots wired to the fragment shader (`#399`); FO76 BSTriShape Bound
  Min Max AABB consumed (`#342`); `NiBlend*Interpolator` indirection
  resolved in animation import (`#334`); Shepperd quaternion fast-path
  renormalised (`#333`); `BSAnimNote` / `BSAnimNotes` parsed and IK
  hints surfaced on `AnimationClip` (`#432`); Oblivion KF import +
  decal slot off-by-one (`#400` + `#402`); stream-derived
  `Vec::with_capacity` sweep through `allocate_vec` (`#408`).
- **ESM parser** — `SCPT` pre-Papyrus bytecode records parsed (`#443`);
  `CREA` + `LVLC` groups dispatched in `parse_esm` (`#442` + `#448`);
  Oblivion CREA indexed and `ACRE` placements recognised (`#396`); FO4
  NIF `HEDR` → `GameKind` bands corrected for FO3 and FO4 (`#439`);
  worldspace auto-pick + FormID mod-index remap when loading cells by
  editor ID (`#444` + `#445`); `CLMT` `TNAM` sunrise/sunset/volatility
  hours threaded through `weather_system` (`#463`); Skyrim `XCLL`
  directional-ambient cube + specular + fresnel extracted (`#367`);
  FNV `LAND` parse failure demoted warn → debug with error context
  forwarding (`#385`).
- **Renderer validation + correctness** — SPIR-V reflection cross-checks
  every descriptor-set layout against shader declarations at pipeline
  create time (`#427`); bindless texture array sized from device limit
  with an `Err` return on overflow (`#425`); `R32_UINT` causticTex
  sampler switched to NEAREST (VUID-vkCmdDraw-magFilter-04553); window
  portal ray fires along `-N` instead of `-V` (`#421`); TLAS
  `instance_custom_index` unified with SSBO position via a shared map
  (`#419`); fog moved from `triangle.frag` to `composite.frag` — kills
  SVGF ghosting on heavy fog (`#428`); grow-only scratch pool applied
  to the TLAS full-rebuild path (`#424` SIBLING); draw-command depth
  sort key switched to IEEE 754 total-ordering (`#306`).

Net: workspace test count 770+ → 867. Net source growth ~75K → ~81K
lines of Rust across 188 source files.

---

## Session 11 — "Men in Black": Audit bundle #341–#438 bug-bash  (2026-04-18, 72 commits)

- **Parser correctness** — Oblivion v20.0.0.5 stability: runtime size
  cache, stream drift detector, v20.2.0.5+ parallax gate.
- **Import path correctness** — normal-map routing,
  NiDynamicEffect affected_nodes, material_kind, BSDynamicTriShape
  vertex extraction, all-8 TXST slots, VMAD has_script.
- **NIF import cache promoted to process-lifetime resource** (`#381`).
- **Sync/cache hardening** — VkPipelineCache plumbed through every
  create site; per-(src, dst, two_sided) blend pipeline cache; TLAS
  build barrier widened; TRIANGLE_FACING_CULL_DISABLE gated on
  two_sided; gl_RayFlagsTerminateOnFirstHitEXT on reflection + glass
  rays.

Net: test count 623 → 770+. Net source ~64K → ~75K.

---

## Session 10 — "Peter Pan": Shadow pipeline overhaul + TAA + BLAS compaction + FO4 architecture

Renderer-quality push that retired the largest remaining visual
regressions and shipped three renderer milestones (M31.5 streaming RIS,
M36 BLAS compaction, M37.5 TAA). Audit bundle `#314`–`#340`.

- **Streaming RIS (M31.5)** — replaced deterministic top-K shadow
  pipeline with 8 independent weighted reservoirs per fragment, each
  sampled from the full light cluster proportional to luminance. Every
  light now has non-zero shadow probability — fixes the "large
  occluder never shadows large receiver" pathology the top-K pipeline
  hit on big overhead lamps. Unbiased weight `W = resWSum / (K ·
  w_sel)`, clamped at 64× to tame fireflies. Directional sun angular
  radius tightened 0.05 → 0.0047 rad (physically correct).
- **TAA (M37.5) — `taa.comp` + `TaaPipeline`** — Halton(2,3) sub-pixel
  projection jitter applied in the vertex shader; motion vectors stay
  un-jittered for correct reprojection. Motion-vector reprojection
  with Catmull-Rom 9-tap history resample. 3×3 YCoCg neighborhood
  variance clamp (γ = 1.25). mesh_id disocclusion detection. Luma-
  weighted α = 0.1 history blend. Per-FIF RGBA16F history images,
  ping-pong descriptor sets, first-frame guard, resize hooks. Camera
  UBO extended with `vec4 jitter` (all 4 shader UBO layouts updated
  in lockstep). Composite's HDR binding rewired to the TAA output via
  `rebind_hdr_views()`.
- **BLAS compaction (M36)** — `ALLOW_COMPACTION` flag on BLAS build,
  async occupancy query, compact copy allocated at exact size,
  original BLAS destroyed via `deferred_destroy`. 20–50% BLAS memory
  reduction on typical cells.
- **FO4 architecture** — `asset_provider` auto-detects BSA vs BA2 from
  file magic at open time. ESM parser extended with `SCOL`, `MOVS`,
  `PKIN`, `TXST`. `BSLightingShaderProperty.net.name` flows through
  `ImportedMesh` → `Material.material_path`.
- **Debug CLI** — console commands `tex.missing`, `tex.loaded`,
  `mesh.info <entity_id>`; evaluator functions `tex_missing()` /
  `tex_loaded()` over TCP; `mesh.info` shows BGSM reference when
  `texture_path` is absent.
- **NIF parser fixes (`#322`–`#325`, `#340`)** — `#322` NiPSysData
  over-reads respect BS202 zero-array rule; `#323` NiMaterialProperty
  variant mapping check file `BSVER` directly, not `NifVariant`;
  `#324` Oblivion runtime size cache prevents cascading parse failure
  after a single bad block; `#325` NiGeometryData `Has UV` only read
  until 4.0.0.2; `#340` pre-intern animation channel names as
  `FixedString` at clip load so the per-frame sampler hot path never
  touches the `StringPool` lock.
- **Reflection + metal quality (`#315`, `#320`)** — route metal
  reflection into the direct path to avoid albedo double-modulation;
  exponential distance falloff on reflection rays plus roughness-driven
  angular jitter.

Net: test count 472 → 623. Zero new warnings.

---

## Session 8 — "Lawrence of Arabia": Papyrus parser, RT performance, landscape, exterior sun  (35 commits)

- **M30 Phase 1** — Papyrus language parser (logos lexer + Pratt
  expression parser, 45 tests).
- **M31** — RT performance at scale (batched BLAS builds, TLAS
  culling, importance-sorted shadow budget, distance-based ray
  fallback, GI hit simplification, BLAS LRU eviction, deferred SSBO
  rebuild).
- **M32 Phase 1+2** — landscape terrain from LAND heightmap records
  with LTEX/TXST texture splatting.
- **M34 Phase 1** — default exterior sun for directional lighting.
- **Fix #251–#284 bundle** — alpha test function extraction (#263),
  dark texture import (#264), instanced draw batching (#272), shadow
  ray budget (#270), subtree cache persistence (#278), Vulkan sync
  fixes (#280–#284), NIF string read optimization (#254), animation
  scratch buffers (#251–#252), performance bundle (#279).
- **Roadmap reprioritization** to renderer-first with M32–M48 tiered
  plan.

---

## Session 7 — "Contact": Starfield BA2 v3 + LZ4 block decompression

BA2 v3 header has a 12-byte extension (not 8) with a
`compression_method` field; LZ4 block decompression via
`lz4_flex::block`. Verified against 22 Starfield texture archives
(~128K DX10 textures) + 53 vanilla FO4 BA2s (v1/v7/v8), zero failures.
BA2 support verified end-to-end for every version/variant.

---

## Session 6 — "Face/Off": N26 closeout + skinning end-to-end + Oblivion parser fix  (35 commits)

Long bug-bash that closed out 26 GitHub issues and tracked down a
long-standing Oblivion parser regression.

**Skeletal skinning, end-to-end (#178)**

- Part A (`923d11b`) — new `SkinnedMesh` ECS component with
  `compute_palette()` pure function. Scene assembly resolves
  `ImportedSkin.bones[].name` → `EntityId` via a name map built during
  NIF node spawn. 8 unit tests cover the palette math.
- Part B (`4c97a36`) — GPU side. Vertex format extended with
  `bone_indices: [u32; 4]` + `bone_weights: [f32; 4]` (44 → 76 B,
  6 attribute descriptions). New 4096-slot bone-palette SSBO on scene
  set 1 binding 3. Push constants 128 → 132 B (`uint bone_offset`).
  Single unified vertex shader — rigid vertices tag themselves with
  `sum(weights) ≈ 0` and route through `pc.model`, skinned vertices
  blend 4 palette entries via `bone_offset + inBoneIndices[i]`.

**N26 dispatch closeout — every "block silently dropped" issue closed**

- `#157` BSDynamicTriShape + BSLODTriShape, `#147` BSMeshLODTriShape +
  BSSubIndexTriShape, `#146` BSSegmentedTriShape, `#148` BSMultiBoundNode,
  `#159` BSTreeNode, `#158` BSPackedCombined[Shared]GeomDataExtra,
  `#150` `as_ni_node` walker helper, `#160` raw `bsver()` for
  non-Bethesda Gamebryo, `#175` `NifScene.truncated`.

**Critical Oblivion parser regression (`afab3e7`)**

- New `crates/nif/examples/trace_block.rs` dumps per-block start
  positions + 64-byte hex peeks. Used to bisect the runtime
  `NiSourceTexture: failed to fill whole buffer` spam on Oblivion cell
  loads.
- Root cause — earlier fix `#149` had added a `Has Shader Textures:
  bool` gate on `NiTexturingProperty`'s shader-map trailer based on
  `nif.xml`. The authoritative Gamebryo 2.3 source reads the count as
  a `uint` directly. The bool gate consumed the first byte of the
  u32, leaving the parser 3 bytes short. On Oblivion (no per-block
  size to recover) this misaligned the following NiSourceTexture's
  filename length, which then read garbage as a u32 ≈ 33 M and bled
  through the rest of the file.
- Reverted the bool gate. All ~80 unique Oblivion clutter / book /
  furniture meshes that were previously truncating now parse to
  completion. Visual confirmation: Anvil Heinrich Oaken Halls renders
  fully populated.

**Quality + correctness fixes** — `#137` lock_tracker RAII scope guards;
`#136` 16× anisotropic filtering; `#134` frame-counter-based deferred
texture destruction; `#152` NiAlphaProperty alpha-test bit;
`#131` NiTexturingProperty `bump_texture` as Oblivion normal map;
`#155` NiBSpline* compressed animation family; `#151` + `#177` skinning
data extraction; `#79` binary KFM parser; `#108` BSConnectPoint::Children
skinned flag byte; `#127` bhkRigidBody body_flags threshold 76 → 83;
`#172` NIF string-table version threshold aligned to 20.1.0.1;
`#50` per-draw vertex/index buffer rebind dedup; `#36` World::spawn
panics on EntityId overflow; cell loader `CachedNifImport` Arc cache.

Net: test count 396 → 472. Zero new warnings.

---

## Sessions 1–5 — "The Right Stuff": Foundational work

Not narrated here; see milestone M1–M22 table in ROADMAP.md and the
commit log on `main` for day-to-day history of the Vulkan init chain,
ECS foundation, NIF parser bring-up, ESM parser, cell loading, and the
M22 RT multi-light system.
