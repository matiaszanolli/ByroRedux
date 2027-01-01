# Smoke tests

The current implementation and remaining cross-game work for interior
godrays are recorded in
[the interior godrays handoff](../engine/interior-godrays-status.md).

`interior-godrays.sh` runs a game-data-free Vulkan comparison of two otherwise
identical interior rooms: one has an unmarked roof opening, the other has a
sealed roof. It captures both normal presentation frames and requires a
localized brightness increase under the opening and outdoor sky confined to
the opening. Build the debug binary first;
set `VK_ICD_FILENAMES` and `BYRO_ALLOW_CPU_VULKAN_DEVICE=1` to use lavapipe.
The captures and logs remain in the printed `/tmp/byro-godray-smoke.*` directory.

`exterior-shafts.sh` is the outdoor counterpart (VLM-SH-001, VLM-SH-002). It captures `--shaft-lab`
(a low sun behind a row of slats in open sky) and `--shaft-lab-solid` (one unbroken wall, the control)
in the deterministic `renderer-stepped` mode with only the in-scatter term shown, and requires the open
scene's lit-versus-shadow contrast across the wall to exceed the control's by more than twice the
run-to-run noise of a repeated capture, which is exactly zero in that mode. It needs no game data;
without an engine binary, a display or Python with numpy and Pillow it exits `77`. The captures
stay in the printed `/tmp/byro-shaft-smoke.*` directory. It then measures the alpha-tested card
(VLM-SH-009) from three matched captures (`--shaft-lab-card`, `-card-geo`, `-card-solid`): the cutout
panel's in-scatter over the hole columns must come within 2 % of the same stripes as real holes. The lab also
takes `--shaft-lab-distance <m>` (default 55) to put the camera elsewhere. The shaft gate runs at 55 m and
again at 90 m (VLM-SH-005), each distance with its own crop over the same part of the wall.

`fog-grid-seam.sh` is the grid-reach gate (VLM-HF-007, scenario A6). It pins a camera on FNV (the Goodsprings
door arrival pose) and Skyrim (an elevated Whiterun pose), captures each at `--fog-grid-far-m` 128 twice and at
512 in `renderer-stepped` mode, and prints the mean luminance of the distant regions with the repeat's noise. It
fails when a distant region moves more than `SEAM_TOLERANCE` levels (default 2.5 of 255) when the grid's reach
changes; `GATE=0` makes it measure only. The three captures per game stay in the printed `/tmp/byro-fog-seam.*`
directory. It needs FNV and Skyrim SE data (`BYROREDUX_FNV_DATA`, `BYROREDUX_SKYRIMSE_DATA`), a display or
`xvfb-run`, and Python with numpy and Pillow; exit `77` when one is missing.

`exterior-shafts-content.sh` is the A8 measurement on content (VLM-SH-006, -012, #6773). For FNV, FO3, Oblivion,
Skyrim and FO4 it captures the view named for VLM-SH-012 in the deterministic `renderer-stepped` mode: the finished
frame and the froxel in-scatter radiance view at 12:00 and the view's low-sun hour, with the froxel sun shadow on and
off (`BYRO_FROXEL_SUN_OCCLUSION`), plus a repeat of the low-sun radiance pair (10 captures a game). It prints the shaft
contrast over each view's fixed sample region and exits `1` unless every view's low-sun value is at least 0.05 and more
than twice its repeat noise (PRD §10 Q15); noon is printed, not judged. A pass does not mean the shaft shows in the
finished frame, and the Oblivion view is temporary. Needs the five games' data, a display or `xvfb-run`, a Vulkan
device, and Python with numpy and Pillow. The `all` run exits `77` if any fixture is missing. Each capture uses
isolated settings, and the measurement rejects frames that are not 1280 × 720. Setting `BYRO_CONTENT_CAMERA_POS` and
`BYRO_CONTENT_CAMERA_FORWARD` together scouts another pose on one fixture: 12:00, 07:00 and 17:30, radiance
statistics only, no verdict.

`interior-shafts-content.sh` is A9, the interior day / night pass on real cells (VLM-INT-001 to -003, #6727). For each
listed cell (the sun-path census's list: `shaft` cells the census predicts can show a shaft, `sealed` controls with no sun path, and `gap` cells with an authored sun and no medium, which are reported and never fail the run) it boots the cell held open
on the free camera (`--fly`), with the clock paused and the exposure fixed, prints the inventory of fog volumes and sky
apertures the engine built, then for four initial poses (`cam.tp` onto the cell's volumes: sky apertures first, then light-shaft volumes) captures the
froxel in-scatter view at `time.set 12`, `time.set 0` and `time.set 12` again. The two noon frames bracket the midnight one,
so their difference is the noise floor. A `shaft` cell passes when the pixels where noon beats midnight by more than
max(3 levels, twice that noise) cover at least 0.1 % of the frame; a `sealed` control passes when no pose does. It measures
the remaining shaft or aperture volumes when the initial four miss the threshold. It prints
the pass count per game, exits `1` on any failure and `77` when a dependency is missing. `BYRO_INTERIOR_ROUTE=door`
runs VLM-INT-004: each cell is left through its exit door and re-entered through the exterior door that leads to it
(`door.list` names the loaded doors by destination; a cell with no such door reports `no-route`, and an FO4 exterior
loads slowly, so the wait for it is up to five minutes). `no-route` fails the run like any other unmeasured cell; the
owner-approved direct-only controls report `N/A` and are not counted. The run also exits `77` when no counted cell got
past boot.
The verdict reads the largest coherent blob of the day / night mask (opened with a 3×3 square, 8-connected, as a share of the frame; `lib/coherent_blob.py`) against a floor of 0.08 %, which `BYRO_INTERIOR_BLOB_MIN` overrides. Every run records `region_frac`, the pixel count used before, beside `blob_frac`; `BYRO_INTERIOR_GATE=region` judges it at its old 0.1 % floor.
`--inventory-only` stops after the inventory;
`BYRO_INTERIOR_ONLY=<cell,...>` runs chosen cells. Needs the games' data, a display or `xvfb-run`, a Vulkan device and
Python with numpy and Pillow; it takes about half an hour. Captures, logs and `results.json` stay in the printed directory.

`beam-converter-coverage.sh` is the VLM-INT-006 live converter coverage, per game, base and DLC (#6727). The denominator is
`baked_beam_census --refs` (every REFR whose base model path holds `lightbeam` or `godray`, each plugin parsed on its own and
its FormIDs read through its own `MAST` list); the numerator is a held engine per cell, or per 3×3 exterior grid, on the
placement's own owner chain: `entities FogVolume`, then `mesh.info`, whose `REFR FormID` names the placement that made each
volume. A placement is converted when at least one live volume carries its (plugin, local id). It prints a per-game table (base
and DLC, interior and exterior), the models whose placements stay unconverted, and any target that did not boot; reusing
`BYRO_BEAM_OUT` resumes a run. It runs one engine at a time under its own `xvfb-run`, exits `77` when a binary or the games' data
is missing, and for Fallout: New Vegas needs `BYRO_BEAM_FNV_ROOT`, a vanilla view without the install's loose meshes. A full run
is about 1,300 boots and takes a few hours.

Manual / scripted smoke checks that need a Vulkan device and a windowed
engine instance. Most also need out-of-tree BSA / ESM game data; the controlled
`interior-godrays.sh` scene does not.

Each script targets a specific milestone close-out gate. Missing game data is
an explicit `SKIP` with exit code `77`, never a pass. The ordinary CI lane
invokes all three playable-slice scripts to pin that contract; the manually
dispatched `Playable Smoke Gates` workflow runs the real gates on the
`byroredux-game-data` self-hosted runner. `m-exteriors.sh` and
`m34-day-night.sh` honour the same contract (#4489): when every selected
profile SKIPs and none ran, the script exits `77` with a SKIP banner — its
summary keeps the per-profile SKIP rows, but the exit code is never green.

Renderer/material correctness has a separate manually dispatched
`RT Correctness Gates` workflow. Its material job runs the five-game provider
matrix below on a runner carrying both `byroredux-rt` and
`byroredux-game-data`, and retains the complete capture directory for 30 days.

## Playable-slice gates are game-parameterised (#3039)

`p0-door-interaction.sh`, `p1-character-traversal.sh`, `p2-melee-core.sh`,
`p5-save-restart.sh`, `p5-f5-f9-quicksave.sh`, `p5-door-transition.sh`,
`p5-soak.sh`, `p3-hud.sh`, `p3-player-body.sh` and
`w1-water-traversal.sh` take the title as their first argument (or
`BYROREDUX_SMOKE_GAME`), defaulting to `skyrim_se`:

```bash
docs/smoke-tests/p0-door-interaction.sh          # Skyrim SE (default)
docs/smoke-tests/p0-door-interaction.sh fnv      # Fallout: New Vegas
docs/smoke-tests/p0-door-interaction.sh fo3      # Fallout 3: Moriarty's Saloon exit
docs/smoke-tests/p5-save-restart.sh fnv          # isolated save/process restart
docs/smoke-tests/p5-save-restart.sh fo3          # Fallout 3: Moriarty's Saloon
docs/smoke-tests/p2-melee-core.sh fo3            # Fallout 3: Moriarty's Saloon corpse save/restart
docs/smoke-tests/p0-door-interaction.sh fo4      # Fallout 4: Med-Tek Research exit
docs/smoke-tests/p2-melee-core.sh fo4            # Fallout 4: Med-Tek feral-ghoul corpse save/restart
docs/smoke-tests/p3-player-body.sh               # Skyrim SE: player body attach + view toggle
docs/smoke-tests/p3-player-body.sh fnv           # FNV: the runtime-path player body + race head
docs/smoke-tests/p3-hud.sh fnv                   # FNV: HP / AP / RAD + an objective from a stage result script
docs/smoke-tests/p4-fnv-quest-route.sh           # FNV: Sunny's force-greet -> linked topic -> result scripts start VCG02 -> objective chain
docs/smoke-tests/p5-fnv-quest-persistence.sh     # FNV: VCG02 + the meeting variable vs F9 + process restart
docs/smoke-tests/fnv-new-game.sh                 # FNV: --new-game -> intro quest -> the five chargen screens -> Doc Mitchell's opening -> VCG02 -> Goodsprings
docs/smoke-tests/fnv-vcg02-route.sh              # FNV: VCG02 in the saloon -> Sunny leaves through a load door (cross-cell actor travel) -> the shooting range -> her bark, a live Enable, the rifle -> three bottles
docs/smoke-tests/fnv-ghost-town-gunfight.sh      # FNV: post-tutorial fixture -> live Enable of Cobb's trigger -> Ringo and Sunny's recruitment -> gunfight start -> scripted deaths -> stage 100 and quickload
docs/smoke-tests/xct-scripted-move.sh            # FNV: Goodsprings, the saloon unloaded -> Sunny's logical identity -> ObScript MoveTo moves her across spaces through the ledger (XCT scenario 3)
docs/smoke-tests/xct-census.sh [game]            # every unloaded actor with a cross-space package sent offscreen -> the clock advanced -> all Arrived or Unroutable with a reason; prints the arrival rate (XCT scenario 4)
docs/smoke-tests/music-fo3.sh                    # FO3: cell music (public / dungeon / 1NoMusic), the exterior default, battle + recovery, level-up and death stings, the movie Hold layer (MUS scenarios 2-5)
docs/smoke-tests/music-fnv.sh                    # FNV: Sloan's audio-marker media set by day and night, Goodsprings' Neutral then (SetFactionReaction) Enemy set, the intro's PlayBink raises no Hold (MUS scenarios 6, 5)
docs/smoke-tests/music-oblivion.sh               # Oblivion: Public / Dungeon cell categories, StreamMusic Random on the Script layer, a missing streamed file, the death sting (MUS scenario 7)
docs/smoke-tests/xwma-effects.sh                 # FO4: Med-Tek boot loads the default `.xwm` footstep and splash from `Fallout4 - Sounds.ba2` and `snd.failed` is empty (xWMA scenario 3); a loose root's broken `.xwm` wins over the archive's and is listed (scenario 7, loose half); does not hear audio
docs/smoke-tests/xwma-music.sh [skyrim_se|fo4]   # xWMA scenario 4: exterior and combat selections advance during ducking, then exterior gain returns
docs/smoke-tests/bik-flags.sh                    # FNV: PlayBink flags reach the player (mute / pause hold in video.status); video.skip ends an interruptable movie and not another (BIK scenario 3)
docs/smoke-tests/bik-start-sequence.sh [game]    # oblivion / skyrim_se / fo4: the start sequence from the INI / exe defaults plays to its last frame; on fo4 a Bink 2 movie with its first audio track (BIK Phase 3, scenario 4)
docs/smoke-tests/p5-f5-f9-quicksave.sh fnv       # F5/F9 bound-input quicksave/quickload + graceful quit + validation
docs/smoke-tests/p5-quest-persistence.sh         # Skyrim SE: MS01 objective state vs F9 + process restart
docs/smoke-tests/p5-door-transition.sh fnv       # save/reload both sides of the P0 door route
docs/smoke-tests/p5-soak.sh fnv                  # 30-min repeated transitions/saves soak (BYROREDUX_SOAK_MINUTES)
docs/smoke-tests/sm1-story-manager.sh            # Skyrim SE: Story Manager CLOC dispatch starts quests live (#5366)
docs/smoke-tests/m43-adia-conversations.sh       # Skyrim SE: NPC pairs raise ADIA, the Story Manager starts a conversation quest, its scene plays (M43)
docs/smoke-tests/m43-item-drop.sh                 # Skyrim SE: dropping an item spawns a reference and REMP starts a quest on it (M43)
docs/smoke-tests/m43-crafting.sh                  # Skyrim SE: crafting at the nearest bench consumes, yields, and CRFT starts a quest (M43)
docs/smoke-tests/m43-mines.sh                     # FO4: a placed proximity mine trips on the player, burns its fuse and detonates (M43 TMEE)
docs/smoke-tests/m43-attraction.sh                # FO4: the attraction rules, keywords and carriers load from the real master (M43 AOBJ)
docs/smoke-tests/m43-attraction-reaction.sh       # FO4: a created matching NPC and object (Deacon + his info object) bring an AOBJ reaction live (M43)
docs/smoke-tests/m43-hello.sh                      # Skyrim SE: staged movers among Whiterun's real conversation participants raise AHEL (M43)
docs/smoke-tests/m43-node-window.sh                # FO4: a node's HNAM reset window blocks a re-fire for 48 h and lets it through after (M43)
docs/smoke-tests/m43-tempering.sh                 # Skyrim SE: a held Steel Sword is improved in place at the grindstone (M43)
docs/smoke-tests/crafting-mods.sh                 # Skyrim SE: a light fixture mod's recipe override, deletion and addition reach Whiterun's tanning rack (crafting Phase 1, #7656)
docs/smoke-tests/crafting-fnv.sh                  # FNV: Goodsprings workbench, reloading bench and tutorial campfire: own categories, free refusals, exact ledgers, the workbench's own script opens its page, and Dead Money's vending machine does the same behind its code note (crafting Phase 1, #7656)
docs/smoke-tests/crafting-fo3.sh                  # FO3: Moira's schematic workbench: note acquisition and tiers, all seven schematic branches with exact ledgers, conditions, the stat and achievement 40, and a save and load (crafting Phase 2, #7657)
docs/smoke-tests/crafting-fo4.sh                  # FO4: Railroad HQ stove, weapons and armor workbenches: authored count, 10mm receiver, leather lining (crafting Phase 3, #7658: stove, 10mm and leather-chest mods with their stats, the junk ledger, save/load)
docs/smoke-tests/crafting-starfield.sh            # Starfield: POI064RedDevilHq01 batches, research and modification across save/load (crafting Phase 4, #7659)
docs/smoke-tests/skyrim-oil-pool.sh              # Skyrim SE: walk the same Bleak Falls oil-pool trigger with a torch or sword, verify stock settings and the equipment check with live Papyrus property overrides (Hand Equipment §7.2)
docs/smoke-tests/cloud-styles.sh                 # Cloud styles Phase 3: zone profiles and weather-driven cloud types (CLD-ZONE, CLD-WX)
docs/smoke-tests/cloud-styles.sh fnv             # Cloud styles on Fallout New Vegas
docs/smoke-tests/skyrim-block.sh                 # Skyrim SE: Mikael's dagger hits a shield, sword, torch and bare-hands player at Block 100 (HND-READ-004)
docs/smoke-tests/perk-entry-points.sh [fnv|activate|skyrim]  # FNV: levelup perk refuses a failing condition (naming it), takes Swift Learner, perk.compose shows it, no authored hook is Pending; activate: m65-robotics-expert.sh; Skyrim: an Ability perk's spell is in SpellList once, before and after F5/F9 (M24.2)
docs/smoke-tests/m43-armor.sh                      # Skyrim SE: a worn cuirass gives an armor rating and physical damage reduction per UESP's formula (M43)
docs/smoke-tests/m43-fo4-actions.sh                # FO4: a locked terminal is hacked, a lock picked with a bobby pin, a pistol aimed — HACK / LOCK / IRON raised live (M43)
docs/smoke-tests/m43-skyrim-actions.sh            # Skyrim SE: a word taught, the player jailed by a guard's call, the sentence escaped — NVPE / ARRT / ESJA raised live (M43)
docs/smoke-tests/dt1-dialogue-layers.sh          # FNV: Doc Mitchell's greeting, mouth pose and PACK-driven force-greet. `fo3`: Gob's voiced greeting at Moriarty's Saloon with mouth reset on completion and interruption (#5367, #5429). Both check the dialogue MenuXml page (#6666).
docs/smoke-tests/vats-targeting.sh [fnv|fo3]   # VATS freeze, limb pricing at the player's weapon skill, and AP-charged queue execution (#6645, A2/A3)
docs/smoke-tests/vats-playback.sh              # FNV, headless: confirm plays the queue under a camera shot's time scale, the player's body takes the weapon's attack clip, the shot's authored camera draws the view, ActionPoints is charged once (#6647, A5)
docs/smoke-tests/vats-menu.sh fnv              # FNV: installed VATS document, scan and queue parity, time ownership, cancel and confirm (#6648, A6)
docs/smoke-tests/vats-menu.sh fo3              # FO3: the same gate on its installed VATS document (#6648, A6)
docs/smoke-tests/m42-eat-sleep.sh              # FNV: Eat/Sleep schedule procedures — window selection, idle-not-seat for a non-resident In-Cell package (#M42)
docs/smoke-tests/m42-package-procedures.sh    # FNV: creatures never take furniture (#5495), UseWeapon torchers, Motor-Runner UseItemAt + Eat seat step, Atomic Wrangler furniture Find (M42)
docs/smoke-tests/m42-oblivion-packages.sh      # Oblivion: the Bravil castle dinner seats its Eat diners on chair_leftenter.kf (AIP-SIT-001); the Moth priest's Find-a-container installs, picks a container and walks 500+ units up a ramp and under low ceilings; activation waits on in-cell doors opening (AIP-DOOR, AIP-FIND-007; `STRICT_FIND=1` requires it) (M42)
docs/smoke-tests/m42-skyrim-ambient.sh         # Skyrim SE: the Bannered Mare's Sandbox patrons sit on chair_leftenter.hkx with their AnimationPlayer parked on its last frame (AIP-SIT-002) (M42)
docs/smoke-tests/m47-2-bleedout.sh             # Skyrim: an essential NPC bleeds out and gets back up; a plain one dies (M47.2)
docs/smoke-tests/fo4-ragdoll.sh                  # FO4: XRGD-posed ghoul / human corpses + ghoul and raider ragdolls on death + a starts-dead molerat, validation-clean (#6070)
docs/smoke-tests/dt2-skyrim-forcegreet.sh        # Skyrim SE: ForceGreet-tree PACKs, Irileth's FUZE greeting and mouth reset after playback and interruption, and the dialogue SWF (#5367, #6666, #6670)
docs/smoke-tests/m47-3-obscript.sh               # FNV: ObScript object scripts (OnLoad / OnTriggerEnter / OnDeath) and an item's OnAdd+RemoveMe run live (M47.3)
docs/smoke-tests/m65-stealth-detection.sh        # FNV: the detection tick, sneaking in the Prospector Saloon — a detector Lost behind cover, Seen beside it, and the indicator's label (M65, PRD scenarios 5 and 9)
docs/smoke-tests/oblivion-level-up.sh            # Oblivion: `levelup` names the class; ModPCSkill / AdvancePCSkill raise base skills by ranks and feed the level count and attribute tallies (skill-use leveling scenario 3; owner-run)
docs/smoke-tests/oblivion-spellcasting.sh        # Oblivion: the player casts Flare at a patron (projectile lands, Health drops, Destruction fed), a ceiling shot misses and feeds nothing, Heal Minor Wounds feeds Restoration, `magic.cast` feeds nothing, Burning Touch at a cupboard lands nothing and feeds nothing (player-spellcasting scenario 3, #7081; owner-run)
docs/smoke-tests/oblivion-fall.sh               # Oblivion: a jump and a 300-unit teleport drop cost no Health and feed no fall experience (the negative half of fall damage, #7056; the damaging fall is unit-tested; owner-run)
docs/smoke-tests/oblivion-ghost.sh              # Oblivion: a ghost with Resist Normal Weapons 100 takes nothing from an iron longsword and loses Health to a silver one (Resist Normal Weapons on the shared hit path; owner-run)
docs/smoke-tests/oblivion-armor.sh              # Oblivion: the player wears the iron cuirass while a patron strikes — each landed hit reads `armor 4%` and deals less than the strike (the armor rating on the shared hit path; owner-run)
docs/smoke-tests/oblivion-block.sh              # Oblivion: the player holds Block with a weapon in hand while a patron strikes — Block banks 1.25 a blocked hit and leaves the unfed list (skill-use leveling, #7054; owner-run)
docs/smoke-tests/door-runtime.sh [oblivion|fnv|skyrim_se|fo4]  # CheydinhalFightersGuild / TempleMothCatacombs02 (Oblivion), JacobstownLodge (FNV), FalkreathJarlsLonghouse (Skyrim SE), InstituteFEVLab (Fallout 4) — authored sequence motion, default state, keyless lock refusal and sound metadata. The Oblivion Moth door also checks key admission (M66, #7059–#7061; owner-run)
docs/smoke-tests/lmc-activation.sh               # FNV, headless (`--list-cells`, no Vulkan): DeadMoney.esm listed before FalloutNV.esm is hoisted behind it; Dead Money and a generated `.esp` bring the archives the New Vegas rule pairs with them; a generated plugin with a missing master is disabled with its patch while a master named in another case matches; a session plugin missing its own master is refused; `--plugin-report` names a Dead Money topic's carriers and changed sub-records; two generated plugins' additions to one levelled list both stand under `merge` and the last wins under `--merge-policy legacy`, one's addition to a form list and the other's removal from it both stand, one's item and promotion and the other's spell on one actor all stand, one's keyword on an activator and the other's dropping its every keyword both stand; three generated mod roots own their plugins and loose files, a later root's texture takes a path from an earlier one, a bare `--esm` name resolves through them, and a root whose only plugin lost its master is disabled with it; the report's profile fingerprint is stable for one profile and changes with the record policy; a generated MO2 profile imports with `--import-load-order … --write boot.toml` and boots through `--boot` with its enabled mods as roots in modlist priority and its plugins in loadorder.txt order (legacy-mod-compatibility LMC-ID-001, -003, -006, -007, -011, -012, LMC-REC-003, -007, LMC-AST-002, -010, #6670)
docs/smoke-tests/lmc-fold-conformance.sh        # FO3 / FNV / Skyrim SE / FO4, headless (an ignored engine test dumps the production fold, no Vulkan): each installed game's official load order (masters, DLC, installed Creation Club in `.ccc` order) plus any `BYRO_FOLD_PROFILES` (`<game>:<plugin list>`, e.g. an imported mod profile) is diffed against `scripts/lmc-fold-oracle.py`, which reads the plugins raw and applies the last-carrier rule: every form present with its record type or gone when its winner deletes it, every placed reference in its winning cell with the winner's base and position, every navmesh kept or deleted as its winner says, the provenance winner equal to the last carrier, no tombstone left in any record category; a FormID whose mod index points past the master list is the plugin's own form and is checked like any other (#7329). Each skipped game and each official plugin left out of an order is named, a game whose order holds only its base master is skipped, and PASS lists the load orders that ran (#7646). Exit 0 conforms, 1 a disagreement, 77 no game data (legacy-mod-compatibility LMC-REC-002, -004, -007, -011, #6670)
docs/smoke-tests/lmc-profile-change-save.sh      # FNV, headless (xvfb), the Prospector Saloon: four plugins generated from the saloon's own CELL; a save made with LMCGone.esp (a placed token reference, two tokens in the inventory), LMCOrderA.esp and LMCOrderB.esp (both moving one static) is loaded live into a session with LMCGone removed, A and B swapped and LMCAdded.esp (moving another static, a Start Game Enabled quest) added: the load completes and reports LMCGone not loaded with its reference left out and its stack removed, LMCAdded's masked edit, the static's new winner and the unseen quest, which runs; the tokens and the placed reference are gone; the changed profile's own save loads back clean; a save made in LMCGone's own room (LMCGoneRoom) loads with the player staying in the saloon, and the next save records the saloon. Exit 0 pass, 1 fail, 77 no data (legacy-mod-compatibility LMC-SAV-002, -003, -004, #6676)
scripts/lmc-conformance.py --corpus-dir <dir>   # FNV / Skyrim SE corpus (opt-in, mods supplied locally under `<dir>/<corpus id>/`, never checked in): per installed mod of `assets/legacy_mod_compat/corpus.toml`, rule 1 activates its profile headless (`--plugin-report`: masters resolved from the Data dir or other corpus mods, each plugin loaded and none disabled; an asset-only root opened) and rule 3 runs its `[mod.scenario]` (`--bench-hold` + byro-dbg steps, `--headless` for xvfb); rule 2 is the same headless run's `--preflight --preflight-json`: every file, plugin-named INI key and extender call the mod's own root ships must be classified by the mechanism catalog (an unclassified item fails; a catalogued D5 is reported); rule 4 saves on the profile (at the scenario's launch place, else the fixture's P1 cell), reloads that save in a fresh process on the same profile and saves again, then loads it in a process without the mod's own plugins and root and saves again: every load must restore the player without aborting, and the removal leg's report line for the mod's plugins is shown (LMC-SAV-002). Prints per-mod verdicts (pass / fail / incomplete / blocked) and per-mechanism pass counts, writes `results.json`; exit 0 measured, 1 a failed mod under `--gate`, 77 nothing to run (legacy-mod-compatibility LMC-DX-001, LMC-DX-003, §7.3, #6671, #6676)
docs/smoke-tests/oblivion-archery.sh            # Oblivion: WeapIronBow and Arrow1Iron — a shot at a patron spends one arrow, lowers Health and feeds Marksman, a ceiling shot feeds nothing, a shot is no melee attack (`attacks` unchanged; player-archery scenario 4, #7055; owner-run)
docs/smoke-tests/skyrim-archery.sh              # Skyrim SE: HuntingBow and IronArrow in the Bannered Mare — a shot spends one arrow and lowers Health, `bow.status` reports Archery unfed (player-archery scenario 4, #7055; owner-run)
docs/smoke-tests/oblivion-actor-values.sh        # Oblivion: patron Sneak, detection skill term and live HUD Health after damage (OAV scenario 4; owner-run)
docs/smoke-tests/oblivion-live-load-plugin-set.sh   # Oblivion: a save loaded live across two plugin sets, both directions: the session keeps its own plugins and engine slot (2 or 3) and the saved actor values move onto it; a save made in Knights.esp's priory (NDPrioryoftheNineHouse) loads under Oblivion.esm alone into the safe cell, the Tiber Septim Hotel lobby (SSaveGameSafeCellID), with its values (#7039, #6676; owner-run)
docs/smoke-tests/oblivion-autocalc-timing.md        # Oblivion: the ORIGINAL game's NPC auto-calc timing over the four flag combinations, with a generated test plugin (#7022; owner-run, in Oblivion.exe, not the engine)
docs/smoke-tests/fo3-package-condition.md           # Original Fallout 3, Crimson's GetInCellParam condition and Accompany package with Eulogy inside and outside his pad (M42 Phase 0, #8185)
docs/smoke-tests/zero-duration-packages.md          # Vanilla schedule counts and original Fallout 3 Rivet City guard package selection across the 06:00 start (M42 Phase 0, #8183)
docs/smoke-tests/skyrim-fresh-weekday.md           # Original Skyrim weekday on New and the matching Skyrim.esm header per edition (M42 Phase 0, #8184)
docs/smoke-tests/m65-robotics-expert.sh          # FNV: Robotics Expert deactivates a Lucky 38 securitron from the stance under Chameleon (M65, PRD scenario 7)
docs/smoke-tests/tsd1-height-census.sh           # Skyrim/FNV/Oblivion/FO4 exteriors: every resident terrain layer has a height map (census `terrain.height all`, screenshots per area) (#6195)
```

Every game-specific value — data dir, archives, cell, camera pose, destination
tokens, the exterior route, the frozen melee reference, the water route — lives
in `fixtures/<game>.env`. Adding a title costs one fixture file, not four
script copies. An unknown game exits `2` with a diagnostic, never `77`, so a
misconfigured runner can't look like "data absent".

New fixtures may explicitly list `FIXTURE_GATES` while their other routes are
still unmeasured. Calling an undeclared gate then fails with exit `2`, before
checking data; it is neither a pass nor a missing-data skip. Fallout 3 currently
declares `p0-door-interaction`, `p5-save-restart`, `p5-f5-f9-quicksave`, and
`p2-melee-core`; Fallout 4
declares the measured `p0-door-interaction` and `p2-melee-core` routes; Skyrim SE
declares `p0-door-interaction`, `p1-character-traversal`, `p2-melee-core`,
`p3-hud`, `p3-player-body` (#6614 — both measured green on the Skyrim fixture's `P3_*` block) and
`p6-loading-model` (#5674 — it is the DEFAULT game of every fixture-driven
script, so an undeclared gate there ran an unmeasured route instead of failing
fast; `p5-soak.sh` with no positional now exits `2` naming the missing route). The FO3
combat gate now passes its combat, save, fresh-process reload, and 20-sample
restored-ragdoll checks.
FO4 P2 has the same gameplay and persistence coverage using an explicitly
one-body fallback corpse for the Med-Tek ghoul; it does not claim authored
multi-bone ragdoll fidelity.
Older fixtures without this list retain their
existing gate behavior. Contract checks cover both supported missing-data
paths and explicit rejection of unmeasured routes.

`p5-save-restart.sh` is a persistence **baseline**, not P5 closure. It builds
the current release binaries, uses an isolated temporary save directory and
port (default 19876), moves the character through bound input, saves, stops
the process, restarts with `--load 1`, and requires the saved body pose within
one unit on each axis, grounding, and a successful subsequent save. At least
10 horizontal units of movement must precede the save so default startup
placement cannot masquerade as restoration. FNV and FO3 additionally require
the original loading cover to present before teardown and dismiss after
restore and a destination frame. Logs/saves are retained under the printed
`/tmp/byro-p5-save-restart.*` directory on success and failure. This does not
prove F5/F9 OS-event delivery, inventory/quest persistence, clean Vulkan debug
validation, graceful shutdown, or the 30-minute soak; process termination
here deliberately uses SIGTERM after the save command reports completion.

The four **P5 hardening gates** close exactly those gaps. All drive the engine
through bound input (`input.press quicksave`/`quickload` deliver the same F5/F9
binding edges the window-event path resolves, joining the canonical deferred
`PlayerSaveAction` queue; `engine.quit` requests the shared orderly shutdown):

- `p5-f5-f9-quicksave.sh` (default port 19877) — two F5 ring slots validated
  through `save.info`, F9 in-process pose restore to the *quicksaved* pose
  (not the pre-save spawn, not the post-save moved pose), `engine.quit` clean
  exit 0 with the shutdown teardown logged, and the whole session under
  `BYRO_VALIDATION=1` with zero Khronos validation errors. PASS on FNV, FO3,
  and Skyrim SE (2026-10-01).
- `p5-quest-persistence.sh` (port 19875, Skyrim SE MS01 fixture) — the
  objective chain driven to stage 15 and quicksaved, advanced through the
  stage-36 conditional pair, then F9 must **revert** quest state to the
  quicksaved point (stage 15, objective 22 un-displayed), the restored chain
  must advance live again, and the re-advanced state must survive a graceful
  quit + `--load` restart. PASS 2026-10-01.
- `p5-door-transition.sh` (port 19874) — F5 inside, one E edge through the
  authored door to the exterior, F9 cross-cell restore back to the interior
  standoff, the restored door opens again, and the exterior quicksave
  survives a graceful-quit restart (`--load`, grid + pose). PASS on FNV
  2026-10-01.
- `p5-door-round-trip.sh` (port 19880) — out of the fixture's interior and
  back in through the far door, both by `door.teleport` from
  `interaction.status`, under the headless display. Fails on a device loss or
  on a Skyrim exterior that never dispatched ground cover, which is the hazard
  the route exists for (#6608). PASS on Skyrim SE, FO3 and FO4 2026-11-05. No
  FNV route: its arrival stands past interaction reach from the door.
- `p5-soak.sh` (port 19873, `BYROREDUX_SOAK_MINUTES`, default 30) — repeated
  per-cycle control walks, F5, door transition out, F9 session replacement
  back in; fails on panic, stuck transition, lost player control, a full
  texture registry, or RSS plus swap growing past 1.5× the 3-cycle warmup
  baseline. The curve (RSS and swap per cycle, then the engine's `mem:`
  fields from a `mem` probe, MRS-GRW-001) lands in `soak.csv` under the
  artifacts directory. Before shutdown a `tex.residency`
  probe (M39 A10) fails the run when, unless texture streaming is off, the
  session-peak resident texture bytes exceed 1.03 times the texture budget;
  `BYROREDUX_SOAK_TEXTURE_STREAMING=0|1` and
  `BYROREDUX_SOAK_TEXTURE_BUDGET_MIB` seed the run's isolated settings.

A fixture may also decline a gate. For fixtures without an explicit gate
restriction, `w1-water-traversal.sh` SKIPs (77) any title whose fixture declares
no `W1_*` route, and declares per profile what its water
can physically gate (`W1_HEAD_SUBMERSION`, `W1_BOUNDARY_PHASE`). That is
deliberate: a title gets a route only once one has been measured on its water.
Skyrim's frozen W0 water body has no capsule-traversable shore, so its route is
the northern sea shore at Tamriel (-9,-16), found with
`crates/plugin/examples/shore_probe.rs` and walked live; the river banks that
wedge the controller are recorded in `fixtures/skyrim_se.env`.

Fixture values are *derived from the plugin*, not hand-tuned:

```bash
# doors, destinations, and a camera pose aimed at each (Y-up, paste-ready)
cargo run -p byroredux-plugin --example probe_slice_fixture -- <ESM> <CELL>
# the melee half: reference/base pair, derived Health, weapon leaves
cargo run -p byroredux-plugin --example probe_combat_fixture -- <ESM> <CELL>
```

### FNV status (measured 2026-08-27, `cc666a48`)

This table is historical. Current traversal/combat rechecks, including
intermittent failures, are recorded in
[the playable-slice plan](../engine/playable-vertical-slice.md).

**Current P1/P2 recheck (2026-09-17):** the historical FNV P1/P2 rows below
are superseded. FNV P1 now passes the complete Prospector Saloon round trip:
character-floor settle, normal movement away from and back to the door, both
door activations, two streamed exterior boundary crossings, and the return
interior settle. The complete melee → save → fresh-process reload route also
passes for FNV (`/tmp/byro-p2-melee-core.ZeBhtU`), Skyrim SE
(`/tmp/byro-p2-melee-core.HjBBbh`), and Fallout 3
(`/tmp/byro-p2-melee-core.kHZjTh`). Each P2 run retained the target death
marker, inventory/equipment, a restored 18-body ragdoll, and twenty
finite/bounded post-restart samples. P0 and W1 retain their independently
measured status.

FNV is the project's reference title and had no playable-slice gate at all
before #3039. The gates are landed **honestly red** where the engine is red —
they were not weakened to pass:

| Gate | FNV result | What it found |
|------|-----------|---------------|
| P0 door interaction | **PASS** | `[E] Open` prompt → KeyE → one `ActivateEvent` → `wastelandnv (-17,0)`, 3056 entities |
| P1 character traversal | **PASS** | Current live recheck: floor-stable interior movement, both XTEL doors, two exterior boundary crossings, and return to the interior all completed through normal KCC input. |
| P2 melee core | **PASS** | Superseded by the current melee → save → fresh-process reload route above. |

Skyrim was re-run on the same commit as a refactor control: **P0 and P1 pass
end to end** (P1 including all ten fixture-driven route legs). **Skyrim P2 is
RED for a reason that predates #3039** — `expand_leveled_form_id` no longer
yields the `0001CB64:DraugrBattleAxe:damage=18` leaf for the frozen reference
(only `000236A5:DraugrGreatsword:damage=17` and `0002C672:DraugrWarAxe:damage=9`
survive), so the weapon-family preflight fails. The reference itself
(`000383F7`/`000E9895`, `health=50.0`) is intact. The assertion is byte-identical
to the pre-#3039 inline one, so this is an existing gate regression the fixture
split neither caused nor hides.

Note the FNV probe also shows `derive_npc_actor_values` returning 21 values
with real Health (GSTrudy 240.0, GSSettlerCM 220.0), and live combat applying
`220.0 → 212.0`. #2986's premise (FO3/FNV actors get no `ActorValues`) does not
reproduce at this commit — re-verify it before working from it.

For intermittent P2 input failures, set `BYROREDUX_SMOKE_KEEP_ARTIFACTS=1`
and `BYROREDUX_SMOKE_LOG=error,byroredux::interaction=debug,byroredux::combat=debug`.
The logs distinguish queued/cancelled/refreshed synthetic key pulses from
combat edges rejected by mode or cooldown. Failed runs make a bounded,
read-only attempt to capture player/combat/interaction/death state before
cleanup. The gate uses exact `cooldown_ready=true`, not the rounded
`cooldown=0.000` display, and never retries a missing attack automatically.

After restart, P2 samples `ragdoll.status <restored_actor>` twenty times over
at least ten wall-clock seconds. Every sample must contain all expected
physical bodies, finite poses/velocities, and a maximum distance from actor
placement within the fixture's 512-unit bound. This catches the previous
million-unit corpse explosion that `GetDead = 1` alone missed. It is not an
exact-pose comparison or a long soak. Logs are `corpse.restored.<sample>`.

## The second route: Fallout: New Vegas (2026-10-22)

The playable slice's second title runs the whole P0–P5 set on the FNV fixture
(`fixtures/fnv.env`): the P0–P2 and P5 scripts with `fnv`, plus the FNV-only
`p4-fnv-quest-route.sh` and `p5-fnv-quest-persistence.sh` — VCG02 "Back in the
Saddle" moves on ObScript result scripts, a different shape from Skyrim's MS01
route. Two fixture fields carry what the title does on its own at boot:

- `FIXTURE_BOOT_CONVERSATION=1` — Sunny Smiles force-greets the player in the
  saloon. `smoke_end_boot_conversation` waits for the greeting (the greeter
  walks first) and ends it; the line's End result script records the meeting,
  so a session restored from a save (`restored` mode) is not greeted again.
- Vanilla tutorial boxes — CGTutorial shows "Radiation" on the first rads, and a
  box pauses the world until answered. `smoke_answer_message_boxes` answers them
  through `ui.answer`, as a player would.

**Headless runs.** `xvfb-run` alone still opens the window on a Wayland session
(winit prefers Wayland), so the user's real input reaches the gate's engine.
`SMOKE_HEADLESS` (`env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run -a`) is
the prefix the P3 / P4-FNV / P5-quest scripts launch with, and any gate can run
headless whole: `env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run -a
docs/smoke-tests/p2-melee-core.sh fnv`. The exception is
`p1-character-traversal.sh`, whose route is frame-counted input holds: at Xvfb's
~31 FPS each hold travels ~4.6× as far as at the desktop's ~140, and the
"align with saloon entrance" leg overshoots the door — run P1 on a display.
`p5-soak.sh` had the same dependence (a fixed 90-frame walk back did not cancel
the walk out, so the standoff drifted out of the door's reach by cycle 12
headless, and NPC traffic crossing the door aisle — Sunny now goes about her
day instead of re-greeting — made it worse). Each cycle now quicksaves at the
standoff first and returns there by F9 (an in-cell quickload) instead of a
walk back, so it runs headless; a walk-out an NPC blocks retries another
direction, and control counts as lost only when no direction moves the body.

## Procedure shape

All smoke tests follow the same workflow:

1. Spawn the engine in the background under `--bench-frames N --bench-hold`
   so the bench summary lands and the embedded TCP debug server (port
   9876 by default) stays reachable after the bench window closes.
   Release builds bind the server only behind the explicit
   `BYRO_DEBUG_SERVER=1` opt-in (63c0aee3b) — every release harness here
   sets it on the launch, a rule pinned statically by
   [`scripts/check-byro-dbg-harness-contracts.sh`](../../scripts/check-byro-dbg-harness-contracts.sh).
2. Wait for the `bench-hold:` notice in the engine's stderr (signals
   the engine is held open, attach window). An engine whose debug server
   cannot bind its port (after retrying a busy one for 5 s — the previous
   gate's engine still shutting down) exits with status 2 and a
   `bench-hold-unavailable:` line, so the gate's "engine exited" check fails
   it at once and no engine is left holding the port for the next gate.
3. Pipe a command sequence into `byro-dbg` (it reads stdin
   line-by-line and exits on EOF):
   ```
   echo -e 'entities\nfind Inventory\ntex.missing\nquit' \
     | cargo run --release -p byro-dbg
   ```
   The `screenshot` command takes a **bare filename** and writes under
   the engine cwd's `screenshots/` dir — capture a bare name and `mv`
   the file out, as `p3-hud.sh`'s `capture_screenshot` does; a path
   argument is rejected ("screenshot path must be a filename inside
   screenshots/", 63c0aee3b / #5142).
4. Assert on the captured output and SIGTERM the engine.

> **Why `kill -TERM "$engine_pid"` is enough here, and is not enough in
> `/audit-runtime` (#3560).** These scripts background `cargo run`, and on
> Unix `cargo run` **`exec`s** the binary — measured: the backgrounded job's
> `$!` and the engine's own PID are the same number, and a `TERM` to it kills
> the engine. The runtime-audit harness backgrounds `xvfb-run` instead, which
> runs its command as a **child** (`DISPLAY=… "$@"`, no `exec`), so the same
> signal kills only the wrapper and leaves the engine alive holding port 9876
> — which silently mis-attributed one game's telemetry to the next. If a
> smoke test ever gains an `xvfb-run` (or any other non-`exec` wrapper),
> resolve the engine's real PID with `pgrep -x byroredux` and kill that, the
> way `.claude/commands/audit-runtime/capture.sh` does. Note `-x`: `pgrep -f`
> matches the harness's own command line.

Both the `--bench-hold` flag and the debug-server's component
registry are the load-bearing infrastructure — pre-`73adffb` (`bench-
hold`) the engine exited too quickly for `byro-dbg` to attach, and
pre-this-patch the equip components weren't registered so `find
Inventory` returned nothing.

## Tests

| Script | Milestone | Verifies |
|--------|-----------|----------|
| [`../../scripts/material-provider-matrix.sh`](../../scripts/material-provider-matrix.sh) | RT recovery R5.5 provider baseline | Runs three cold processes for Oblivion, FNV, Skyrim SE, FO4, and Starfield; keeps one loaded world per run while capturing direct/lobe/role views; retains sampled 26-role `mat.dump`, `tex.missing`, manifests and SHA-256 provenance; requires inline-NIF sources on legacy titles, a present BGSM/BGEM fill on FO4, and a real CDB `.mat` reference on Starfield; gates measured pixel-domain repeatability after per-mode settling. Invoke under Xvfb as documented in the script header. |
| [`m-light-portal-sky.sh`](m-light-portal-sky.sh) | M-LIGHT A12 (RLT-IBL-006) | Boots FO4 `DBTechHighSchool01` (Show Sky) held open with a control engine and the build under test, pins the exposure, shoots `indirect_only` and `traced_share` at noon, midnight and noon again, and reports each engine's mean level, the noise floor and head minus control per hour: with RLT-IBL-006 an escaping GI path reads the portal sky cube instead of the authored ambient. A report, not a gate. Needs a Fallout 4 install and `BYROREDUX_MITSUBA_PYTHON`. |
| [`p0-door-interaction.sh`](p0-door-interaction.sh) | Playable slice P0 close-out | Game-parameterised (#3039). On Skyrim: loads the Bannered Mare at a deterministic camera pose, selects the authored XTEL exit, observes the native `[E] Open` prompt, injects one physical `KeyE` pulse through `ActionBindings`/`ActionState`, and requires exactly one canonical `ActivateEvent` plus a completed deferred transition to `WhiterunWorld (6,-2)`. The 2026-08-10 close-out run passed with 5,183 source-cell entities. Fallout 3 now passes Moriarty's Saloon → MegatonWorld (2026-09-17): 2,635 source entities, one `KeyE` edge, and the authored `(-1,-7)` exterior arrival. Fallout 4 also passes its measured Med-Tek Research → Commonwealth route: 39,533 source entities, one `KeyE` edge, and the authored `(5,13)` exterior arrival. |
| [`p1-character-traversal.sh`](p1-character-traversal.sh) | Playable slice P1 traversal gate and MOT S7 baseline | The fixture drives the binding-aware Rapier capsule away from the door and back, activates both sides of the XTEL door, crosses two streaming boundaries and requires grounded control after the round trip. Append `--simulated-time` after `fnv` or `skyrim_se` for a headless S7 run with movement holds measured in 1/60 s steps and a JSON record of the grounded waypoints. |
| [`p2-melee-core.sh`](p2-melee-core.sh) | Playable slice P2 combat-core checkpoint | Game-parameterised (#3039). On Skyrim: preflights CELL `000371DE`, grounded reference/base `000383F7`/`000E9895`, and the two Draugr weapon leaves the deterministic LVLI expansion really reaches (#3417); uses setup-only `combat.approach` to place the real character capsule on nearby authored collision; then requires `grounded=true` for every bound attack needed to reduce 50 Health to zero. Damage is derived from live `inventory.status` (authored `EquippedWeapon` or the documented unarmed fallback), not pinned to a literal. The gate also proves `settings.status` is live before requiring one `Dead` transition and the existing 18-body ragdoll. FO4 likewise passes Med-Tek's 180-Health feral-ghoul route, whose corpse is the decoded 18-body, 17-joint `bhkRagdollSystem` ragdoll (#6070). Closes with vertical-slice gate 5 (#3009): saves a slot, verifies it decodes with an `Inventory` column, terminates the engine, relaunches the identical invocation with `--load`, and requires the id-free half of `inventory.status` plus the equipped-weapon line to come back unchanged. Saves are redirected to the harness temp dir via `BYROREDUX_SAVE_DIR`, so the operator's own ring is untouched. |
| [`w1-water-traversal.sh`](w1-water-traversal.sh) | WATAL W1 — real-character water traversal | Game-parameterised. Walks the real `CharacterController` capsule shore → swim → dive → surface → shore → water-adjacent cell boundary through `ActionBindings` → `ActionState` → the Rapier KCC, with no teleport in any route leg (`input.look` writes the same yaw/pitch accumulator mouse look owns, and while swimming pitch is a *movement* input — the dive control, per OpenMW `movementsolver.cpp:161-165`). Gates the swimming/grounded exclusion, the player's canonical `WaterContact` reaching `water.contacts`, the "don't swim up into the air" surface clamp under 240 frames of held upward swim, a water exit that starts from rest, support retained across the streaming boundary, and a bounded camera-waterline transition count (the anti-strobe check). Fixtures declare what their water can gate: FNV Lake Mead is the deep profile (head submersion + camera waterline); `skyrim_se` runs the northern sea shore at Tamriel (-9,-16) (the river banks that wedge the controller are recorded in its fixture). |
| [`w2-dynamic-water.sh`](w2-dynamic-water.sh) | WATAL real-data dynamic-body gate | Game-parameterised through the fixture's `W2_*` block (FNV only: no other title's fixtures hold an authored body in water). No spawn, no teleport: FNV Lake Mead's cell data drops two clutter bodies into the lake as it loads. Watches `water.contacts` / `phys.stats` over real time and gates that each reaches the canonical `WaterContact` sink, floats inside the buoyancy equilibrium band (measured submerged fraction 0.6), holds it for a minute (every body that passed the float check must still be listed on each sample, because one that leaves the water drops out of it; `--self-test` runs that decision without an engine, #7570), and that water keeps only its own floats awake (`awake dynamic` never exceeds the wet floats): on calm water they settle and sleep, on wind-driven water they ride the swell, and either way water must never pin the rest of the exterior world awake. |
| [`water-caustics.sh`](water-caustics.sh) | Water caustics energy neutrality (#8129) | Captures the `water_caustic` debug view at two Fallout 4 water poses (`Commonwealth` `-21,22` and `-21,19`), where each sunlit-bed water pixel holds the bed's luminance without and with caustics from the same frame. Requires enough such pixels, a mean ratio within 1 ± 0.05 (light is moved, not added) and a mean per-pixel change of at least 3 % (caustics are not off). `BYRO_CAUSTIC_OUT` keeps the captures; missing Fallout 4 data, `xvfb-run` or NumPy/Pillow is `SKIP 77`. |
| [`m-exteriors.sh`](m-exteriors.sh) | Exterior readiness EX-01 / EX-05 / EX-06 / EX-07 / EX-09 / EX-10 / EX-11 / EX-13 / EX-17 | Cross-game matrix for FNV WastelandNV, FO3 MegatonWorld, Oblivion/Skyrim Tamriel, and FO4 Commonwealth, plus the boundary-only `fo3-wasteland` profile (FO3 Wasteland from (0,0), the one FO3 fixture with object and tree LOD resident, so FO3's moat gate measures something; `all boundary` runs it). FO76 and Starfield are named policy skips (`SKIP 77`, #4507): FO76's baked .bto object LOD is wired (#4488) but terrain/water/fixtures are open scope, and Starfield ships zero baked LOD (#4488 re-verified). `static` mode gates populated exterior captures; `boundary` mode drives the deterministic three-cell `grid-cross` path and additionally requires every full-detail and LOD handoff to settle without supersession, plus a `lod.coverage` gate (#2371, VWD follow-up): zero resident-quad overlaps, zero LOD-vs-full-detail overlaps, zero LOD-vs-VWD-REFR overlaps (the EXAL §5.2 culling rule, checked live), and zero terrain/object LOD keys that churned (left residency and later returned) across the traversal; and a `terrain.seams` gate (#2371 item 7): zero disagreeing shared-edge LAND height/normal vertices between adjacent resident cells — authored terrain shares byte-identical heightmap payloads at a seam, so any disagreement is a real authoring/merge defect, checked live, zero tolerance by design. `boundary` mode also fails an authored LOD family that never became resident (DLOD-GATE-006, #6637) and a nonzero resident-boundary moat for the families a profile can close per cell (DLOD-GATE-005, #6639); `m-exteriors.sh --self-test` exercises both decisions. There are two exemptions to the seam gate. MegatonWorld's authored own-LAND seams (#6500, the `fo3` profile) pass only as the measured five pairs and 160 vertices, matched against the line's whole `dirty_pair_list` (#7569). FO4's known stock `Fallout4.esm` crack (#3306) is matched by its signature (one dirty pair, three vertices) **and** the `terrain-seams:` line's `first_dirty_pair=3,0/4,0` (#6458), so a new 3-vertex crack elsewhere still fails; `m-exteriors.sh --self-test` exercises that decision without an engine launch. `cycle` mode keeps one live world resident while driving sunrise/noon/night, capturing and image-gating every phase and requiring finite environment/pre-tonemap state plus nonzero canonical water at all three samples; Skyrim uses the established water-adjacent BleakfallsBarrowPath `(2,-10)` fixture in this mode. `water` mode freezes one real-data fixture per profile—FNV Lake Mead `(19,13)`, Skyrim's White River `(4,-11)` (the authored RiverWaterFlowNE tile at `(5,-10)`, WATR `0x000E717C`), FO3 Wasteland `(10,-9)` (the Potomac), Oblivion Tamriel `(13,7)` and FO4 Commonwealth `(-4,11)` (ExtLakeWater)—at paired above/below-surface poses (FNV and Skyrim since W0, FO3, Oblivion and FO4 since W2); it requires the intended WATR source, a camera-containing canonical volume, Skyrim's authored nonzero flow, two healthy finite captures, a material pixel delta across the waterline, and a reflection-term floor on the `water_refl` oracle view (#4543). `all water` runs all five frozen profiles. Debug artifacts include `water.dump` and `water.contacts` so plane/material/volume coverage and solver contact can be correlated with each retained image; render-only distant LOD water is reported as `lod-render-only` rather than an interaction-volume failure; leaked `#INT_MIN#`/FLT_MAX no-water sentinels are hard failures. Image health is gated at both ends: `r.health` for non-finite pixels after the scene is rendered (#2736) and `env.health` for the lighting/sky values that feed it (#2368), the latter retained per profile as `env-health.log`. Cycle mode additionally captures every phase under `render.debug composite_term` (pre-bloom, pre-tonemap, linear) and requires the noon-vs-night mean luminance delta to clear both a floor and twice the run-to-run noise of a second noon capture, with noon scene contrast above the ~10/255 washout line — "sky responds to the sun" in pixels, not only in the CPU sun value (#4491). A required telemetry line that is absent (`lod-coverage:` and `terrain-seams:` in `boundary` mode, `r.health`, `env.health`, `tex.missing`, and `spawn-probe:` on the modes that pass no `--fly`) is a hard failure, not a pass (#7585). Unique missing textures stay a WARN for content drift, but at ≥ 2× the profile's calibrated per-profile baseline they hard-fail, because a chrome frame otherwise clears every image gate (#4508). When every selected profile SKIPs on missing game data, the script exits `77` with the SKIP rows retained, never a green pass (#4489). |
| `cargo run --release -p byroredux-scripting --example mq101_conformance` | MQ101 intro vertical-slice preflight | Production ESM/BSA/PEX paths recover the `MQ101` quest plus its typed `SCEN` timelines, aliases, phases, dialogue/package/timer actions, stage/scene-fragment bindings, attached properties, critical intro scripts, cart HKX files, and localized FUZ dialogue. Hard checks verify every scene actor, phase range, DIAL/PACK reference, SCEN-bound PEX asset, and construction of the live `SceneRegistry`/`ScenePlayer` shape. Also reports the exact share of bound quest fragments the current effect lowerer understands. This does not need Vulkan; it proves data ingress and orchestration-plan construction, not actor-alias spawning or dialogue/package execution. Pass a data-directory argument or set `BYROREDUX_SKYRIMSE_DATA` to override the default install path. |
| [`mot-locomotion.sh`](mot-locomotion.sh) | MOT pre-tick movement baseline | Short lateral route for FNV, FO3, Oblivion, Skyrim SE and FO4 from the starts in the [baseline report](../engine/locomotion-baseline.md). By default, reports capsule positions, distances and response as JSON. Append `--pose` after the game and repetition count to capture matched idle and right-strafe render trials. |
| [`r6a_stale_15_bench.sh`](r6a_stale_15_bench.sh) | R6a-stale-15 bench-of-record refresh | Canonical three-cell benchmark suite: Prospector Saloon (FNV synthesized collision), Whiterun (Skyrim control), MedTek (FO4 precombined). Collects FPS / wall_ms / fence_ms / brd_ms / entities / draws / IsCollisionOnly counts. Formats output for ROADMAP.md copy-paste. Enforces CWD rule (run from each game's `Data/` directory). |
| [`p4-quest-route.sh`](p4-quest-route.sh) | P4 authored-objective loop (MS01 in `MarkarthWarrens`) | Activation → owned-topic selection → presented response on the frozen fixture, plus the objective chain's live transitions: stage 15 displays objective 10, 35 displays 35, and 36's conditional pair completes 20 and displays 22 — the completed→next-objective HUD transition. Gates the M47.2 TIF populate telemetry and the string-table resolution of the presented text (caught the bare-relative-`--esm` strings-discovery miss live). Runs under TAA with a fresh settings file; the force-greet blocking branch is a documented WARN. |
| [`p4-fnv-quest-route.sh`](p4-fnv-quest-route.sh) | P4 second route (FNV VCG02 in `GSProspectorSaloonInterior`) | Sunny Smiles's authored force-greet opens her GREETING with no activation; `dialogue.select` takes the line's linked "teach me" topic through the page's selection; the greeting's End result script records the meeting and the opener's Begin result script starts VCG02, completes objective 3, displays 5 and sets stage 10, whose item script runs — no console stage set. Stages 45 / 50 (the world-action stages) then display 30, complete it and display 40. Tutorial boxes are answered; headless. |
| [`p5-fnv-quest-persistence.sh`](p5-fnv-quest-persistence.sh) | P5 quest persistence, second route (FNV VCG02) | The P4-FNV opener, F5, stages 45 / 50, F9: the quest reverts to stage 10 with objective 5 only, the meeting variable survives (Sunny does not greet again) and no stage result script re-runs; stage 45 re-advances live; F5, graceful quit, `--load` restart keeps stage 45 and objective 30. Headless. |
| [`p6-loading-model.sh`](p6-loading-model.sh) | P6 Creation-era LSCR model loading cover (Skyrim SE; FO4 is **not** declared — its run fails `presented before scene teardown`, #6614) | Drives the title's P0 door route: `loadscreen.census` reports eligible screens with a resolvable model pick; the transition begins and presents the cover (`loading.screen: begin`, `model stage … meshes=N`, N ≥ 1) before teardown; a screenshot taken while it is up clears a rendered-frame size floor; the cover dismisses after one coherent destination frame. Skyrim exercises the inline SNAM/RNAM/XNAM pose lane, FO4 the TNAM → TRNS lane. |
| [`m41-ragdoll.sh`](m41-ragdoll.sh) | M41.x Havok ragdoll parse → build → activate (FNV, Doc Mitchell in `GSDocMitchellHouse`) | The FNV `_male/skeleton.nif` ragdoll (18 bodies + 17 joints) attaches a `RagdollTemplate` at cell load; the `ragdoll <id>` command builds the Rapier multibody and reports ≥ `MIN_BODIES` simulating; the bench summary is present, so the solver did not blow up. The visual payoff is watched live. |
| [`m41-equip.sh`](m41-equip.sh) | M41 Phase 2 close-out | Skyrim+ / FO4 NPCs spawn with their default outfit (LVLI dispatch via OTFT walks resolves to base ARMO refs; `Inventory` + `EquipmentSlots` are populated; armor meshes load without `tex.missing` overflow). |
| [`m48-4-oblivion-hud.sh`](m48-4-oblivion-hud.sh) | M48.4 Oblivion MenuXml HUD close-out | The `--hud` route loads `hud_main_menu.xml` + fonts from `Oblivion - Misc.bsa` and menu art from the texture BSA (three `Menus/Menus80/Menus50` resolution sets), renders the HUD over the live frame, and answers `hud.status`. Pixel gate with a full five-filter PNG decode: pinning `hud.values 1.0` then `0.35` must shrink the health fill's contiguous strong-red run 158 → 53 px. The classifier is deliberately strict — the trough's cream ornamentation passes an `r>g+30` filter and merges with the fill into a constant run that hides regressions; both captures are pinned because the boot state is actor-driven (the mine's NPCs feed live `ActorValues`), not deterministic full bars, and each pin settles ≥1s before its capture because the HUD render is change-driven and 33 ms rate-limited. |
| [`m48-5-fo3-hud.sh`](m48-5-fo3-hud.sh) | M48.5 Fallout 3 MenuXml HUD on the game-agnostic profile | Same `--hud` route against the FO3 corpus: the game is discovered from the archives (`Fallout - Misc.bsa` beside `--esm`), meters + compass are assembled from the corpus (grafted `meter.xml` prefabs, instantiated `template_compass_window`) and driven via `_Value`/`cropx`. Pixel gate (five-filter PNG decode): bright, saturated (HUD-coloured) tick-column count in the HP band must shrink 226 → 68 columns after `hud.values 0.3 0.9` (FO3 drives 2 bars), plus a compass-band ink check. Runs on the Moriarty's Saloon interior so the scene behind the HUD is dark; byro-dbg sessions retry once because the FO3 cell keeps streaming past bench-hold. |
| [`m48-5-fnv-hud.sh`](m48-5-fnv-hud.sh) | M48.5 Fallout: New Vegas MenuXml HUD on a DLC launch (#4718) | The FNV twin of the FO3 script, launched with the documented DLC shape `--master FalloutNV.esm --esm HonestHearts.esm --hud` over Doc Mitchell's house. `--hud` used to pick FO3 vs FNV from the `--esm` file name, so this launch got the FO3 profile, `Fallout - Textures.bsa` (none of FNV's HUD art or fonts) and a fully transparent HUD while `hud: loaded` still logged success. Gates: the boot line must name `profile='Fallout: New Vegas'` (the FO3 profile logs `hud: loaded` too), the texture pool must include the `Textures2` sibling, and the compass strip must resolve. Then the same HUD-coloured tick-column pixel gate as FO3 (226 → 68 columns after `hud.values 0.3 0.9`) plus the compass-band ink check. |
| [`m48-6-skyrim-hud.sh`](m48-6-skyrim-hud.sh) | M48.6 Skyrim Scaleform HUD (`--hud` on the Ruffle route) | Launches vanilla `hudmenu.swf` from `Skyrim - Interface.bsa` over the BleakFallsBarrow01 cell with a transparent stage and world input kept alive. Gates: `backend=scaleform` boot + status lines, `hud.debug` showing the GameDelegate callback pair (`call`/`respond`) and driver liveness, and a chrome on/off pixel diff (`hud.off` between captures; world pixels cancel, so the gate is immune to scene brightness). Bars are not gated — vanilla feeds them by GFx object-path invocation, which Ruffle's surface cannot reach (see `crates/ui/tests/hudmenu_protocol.rs`). |
| [`m48-7-fo4-hud.sh`](m48-7-fo4-hud.sh) | M48.7 Fallout 4 Scaleform HUD (AVM2 leg of the same route) | `--hud` on the FO4 fixture (MedTekResearch01): `interface\hudmenu.swf` out of `Fallout4 - Interface.ba2` loads with the injected BGSCodeObj adapter (`state=Some(AdapterInjected)` greppable on the boot line), FO4's 2-bar console (`health`/`ap`) works, and `hud.debug` mirrors the adapter's `__byro*` lifecycle hooks. Chrome on/off pixel diff over the health-bar and compass bands (1954/900 changed px, control 0). Bars are not gated — same GFx object-path limitation as Skyrim (see `crates/ui/tests/fallout4_hudmenu_protocol.rs`: zero gameplay host calls while idle). |
| [`m-trees.sh`](m-trees.sh) | SpeedTree Phase 1.7 close-out | Pre-Skyrim TREE REFRs round-trip through the SpeedTree pipeline: TREE record → `.spt` parser → SPT importer → cell loader extension switch → `Billboard` ECS entity. FNV / FO3 exterior cells must spawn ≥ 1 / ≥ 5 billboard placeholders respectively. |
| [`mem-residency.sh`](mem-residency.sh) | Memory Residency Phase 0 (#7716) and Phase 7 (#7723), PRD §7.2 | Boots the six wave 1 scenes (FNV, Skyrim SE, FO4, Oblivion and FO3 interiors, FNV `WastelandNV` 0,0) and the two wave 2 Starfield scenes (A10 `citycydoniamainlevel` with texture streaming on; A16 `aaaMarkers` with streaming off) headless in the PRD's reference configuration and writes `results.tsv`: peak RSS, RSS at `bench-hold`, swap, process VRAM, load time, entity and texture counts and the camera pose, plus each run's `tex.missing`, and `collision.tsv` (A6): each run's `spawn-probe:` line and `phys.shapes` census. `BYROREDUX_MEM_RUNS` repeats each scene; `BYRO_BIN` / `BYRO_DBG_BIN` measure a control build. A measurement, not a gate: it judges no budget, and a row with non-zero swap is not publishable. Needs the games' data, `xvfb-run`, `nvidia-smi`; exit `1` when a scene fails to boot, `77` when nothing can run. |
| [`m47-triggers.sh`](m47-triggers.sh) | M47.2 compiled-script + trigger close-out | A Skyrim cell loads with `--scripts-bsa "Skyrim - Misc.bsa"`; the engine decompiles each scripted REFR's VMAD-named `.pex` through the recognizer chain and spawns invisible trigger volumes from `XPRM` primitives. Hard gate: the cell loaded (entity floor + bench summary). Soft: the `M47.2 scripts: N REFRs recognized, M trigger volumes spawned` summary line (content / load-order dependent). Point `BYROREDUX_TRIGGER_CELL` at a quest dungeon for trigger-volume coverage. The runtime crossing (enter → quest advance) is unit-tested, not driven here. |
| [`m48-menu-load.sh`](m48-menu-load.sh) | M48 / #3147 archive-backed menu route | The shipped `--menu <swf> --menu-archive <BSA-or-BA2>` CLI opens a vanilla menu end to end: `Archive::open` -> `extract` -> `ScaleformProfile::detect` -> `load_swf_from_resource_provider` -> `register_rgba`. Hard gate: the `ui.menu: loaded` success token is logged, none of the route's five failure arms fired, the UI crate reported neither an unresolved `ImportAssets` dependency nor a stalled archive preload (#3430 — both are non-fatal by design under #2720, so without those greps a menu whose whole font/symbol graph resolved to placeholder movies passed), and `byro-dbg` still attaches afterwards (so a load-then-die is not scored a PASS). Runs FO4 (AVM2) and Skyrim (AVM1); both verified passing 2026-08-26. Everything past `archive_menu_args` needs a Vulkan device, so `cargo test` cannot reach it. |
| [`m48-menu-stack.sh`](m48-menu-stack.sh) | M48 Phase 1 A3 — menu registry and stack (#6653) | Skyrim SE BleakFallsBarrow01 with `--hud`. `ui.menus` after each of boot, `input.press inventory`, `ui.open MessageBoxMenu` and `ui.close MessageBoxMenu cancel` must show the vanilla `HUD Menu` movie open, the expected input owner (world → `InventoryMenu` → `MessageBoxMenu` → `InventoryMenu`) and `devices=1`: the HUD stays open under the installed inventory movie and the message box movie (GUI-REG-003), the topmost menu whose flags claim input owns it (GUI-REG-009), closing returns it to the next owner (GUI-REG-007), every movie shares one wgpu device (GUI-REG-005), and the console opens / closes menus by game-facing name (GUI-OPS-001 / -005). Answers any start-up message box first. |
| [`m48-race-menu.sh`](m48-race-menu.sh) | M48 Phase 5 A9 — interactive race and sex selection menu (#6667) | Game-parameterised; launched from the data folder with the fixture's arguments, not `--game`. Skyrim SE: a new game in Tamriel, MQ101 set to stage 75 (Fragment_13 calls Game.ShowRaceMenu); FNV: a new game in Doc Mitchell's house, VCG01 set to stage 36 (first ShowRaceMenu call). Verifies `ui.menus` lists the menu (`RaceSex Menu` with no code on Skyrim, `RaceSexMenu` code 1036 on FNV) on the native CharGen page as input owner with the world paused; `ui.close <menu> accept` (the name unquoted) queues, the registry drops the menu and the engine logs `closed result=accept`; the quest follows (MQ101 stays running with stage 75 done; VCG01's MenuMode block sets stage 40). |
| [`m48-oblivion-loot.sh`](m48-oblivion-loot.sh) | Oblivion installed item menus | Boots Summitmist Manor Basement in Xvfb. Equips the Iron Longsword through Inventory, cancels a quantity dialog, then takes one Ale. After changing equipment and emptying the cupboard, quickload restores the sword and the remaining nine items. Requires `xwininfo`, Python 3, and libXtst. |
| [`m48-fo4-loot.sh`](m48-fo4-loot.sh) | Fallout 4 installed container movie | Boots Med-Tek Research in Xvfb. Cancels the quantity slider, takes part of a 10mm ammo stack, and quickloads to restore the rounds that remained in the ammo box. Requires `xwininfo`, Python 3, and libXtst. |
| [`m48-skyrim-loot.sh`](m48-skyrim-loot.sh) | Skyrim SE installed item menus | Boots Helgen Keep in Xvfb. Keyboard input takes the Iron Sword from the Warden's Chest and equips it through Inventory. After changing the equipped weapon and emptying the chest, quickload restores the sword and three remaining chest items. Requires `xwininfo`, Python 3, and libXtst. |
| [`m48-skyrim-hud-meters.sh`](m48-skyrim-hud-meters.sh) | M48 Phase 2 A4 — live vanilla Skyrim HUD meters (#6661) | m48-6's fixture (BleakFallsBarrow01, `--hud`). Captures at `hud.values 1.0 1.0 1.0` and `0.35 1.0 1.0`: the health meter band must change and the stamina band (pinned both times) must not, and `hud.debug` must show `SetHealthMeterPercent=found` — the path service reached the movie's own handler. Shared body `lib/hud_meters.sh`, PNG diff `lib/pngdiff.py`. |
| [`m48-fo4-hud-meters.sh`](m48-fo4-hud-meters.sh) | M48 Phase 2 A5 — live vanilla Fallout 4 HUD meters (#6661) | m48-7's fixture (MedTekResearch01, `--hud`). Captures at `hud.values 1.0 1.0` and `0.35 0.35`: the HP and AP bands must change, the control band below the AP bar must not (the compass band is too RT-noisy to be a control), and `hud.debug` must show the HP `MeterBar_mc.Percent` feed `=found`. |
| [`m48-fo4-hud-compass.sh`](m48-fo4-hud-compass.sh) | M48 GUI-HUD-005 — the vanilla Fallout 4 compass follows the heading (#7036) | m48-7's fixture (MedTekResearch01, `--hud`). Captures after `hud.heading 90` and `hud.heading 110`: the East direction marker's tick (white, under the bar) is at the centre, then 60 px left of it (`x = −151 · 20 / 50`); no marker lies right of the centre or far left in either. Bands count near-white ink (`pngdiff.ink`), not differences, since the 2×7 px tick is smaller than the cell's RT shimmer. `hud.debug` must show `ByroCompassEast.x` `=found`. 90 vs 270 would differ only in the letter, which the gate does not read (it draws in the Noto Sans fallback since #6665). |
| [`m43-quest-runtime.sh`](m43-quest-runtime.sh) | M43.1 quest observability | Loads a real Skyrim cell and drives `quest.show`, `quest.aliases`, `quest.start`, `quest.setstage`, and `quest.stop` through the embedded debug server. Hard gates cover production QUST installation, lifecycle transitions, alias diagnostics, final canonical state, and a populated-cell entity floor. Defaults to DA10 (`0x00022F08`, stage 37); override the quest/cell/stage for load-order-specific probes. |
| [`m34-day-night.sh`](m34-day-night.sh) | M34 day/night close-out | Loads a real Skyrim Tamriel exterior and drives `time.set`/`time.show` through sunrise, noon, and night. Hard gates pin climate phase selection, full/no-sun intensity, pause/resume rate retention, multi-day rollover, and a populated exterior entity floor. |
| [`cell-skinned-statics.sh`](cell-skinned-statics.sh) | Cell-placed skinned statics (#7741, #7742), PRD §7.2 items 5, 6, 9 and 10 | Boots each game's census reference cell (FNV TheStripWorldNew `0,-2`, Skyrim SE AbandonedPrison01, FO4 ArcjetSystems01, Oblivion ArenaMatchCell, FO3 DLC05Bridge) and requires `skin.coverage` to report bound cell placements, no rigid fallback and `coverage: full`. On FNV it then streams the cell out and requires the bound count to fall and a flag bone's node entity to be gone. Each game's sequence reference must change its bone palette across a frame pair with no unresolved bone channel (the FO4 one-shot player is rewound first; needs `python3`). The FO4 and Skyrim SE graph references (the latter also needs `Dragonborn.esm`) must rest until sent an event, then move. Takes `fnv`, `fo3`, `fo4`, `oblivion`, `skyrim` or `all`; exit `77` when no game data is present. It judges nothing about how the frame looks. |
| `cargo test -p byroredux --test skinning_e2e -- --ignored` | M29 skinning close-out | FNV `NiSkinInstance` + SSE `BSSkinInstance` full import chain: bones populated, names round-trip `node_by_name`, partition-local → global bone-index remap correct, per-vertex `bone_indices`/`bone_weights` in bounds. Needs `BYROREDUX_FNV_DATA` + `BYROREDUX_SKYRIMSE_DATA`. |

### Assertion shape

Each script splits checks into **hard** (script exits non-zero on
miss) and **soft** (logs `WARN`, no exit code change). The split
matches the audit-severity model: hard fails point at engine
regressions; soft warnings point at environment / archive-coverage
drift that doesn't indicate a code bug.

For `m-exteriors.sh`, the entity/draw floors are calibrated below the
2026-08-04 five-game radius-1 baseline. PNG health additionally requires RGB
mean `(0.01, 0.98)` and standard deviation `> 0.005`.

Run the modes explicitly:

```bash
docs/smoke-tests/m-exteriors.sh all static
docs/smoke-tests/m-exteriors.sh all boundary
docs/smoke-tests/m-exteriors.sh all cycle
```

Cycle mode is the deterministic day/night + water-adjacent gate. It does not
restart between phases: `time.set` resamples the live environment, each debug
screenshot advances the renderer, and the following health sample therefore
covers the image just captured. All five installed profiles must retain at
least one canonical water plane with a valid volume or render-only LOD role.

Boundary mode defaults to 900 logical movement/capture frames and crosses three
complete exterior cells. The path pauses at each boundary until both
full-detail and LOD work settle, so a faster renderer cannot accidentally give
streaming less wall time; inserted hold frames are included in the reported
frame distribution and total bench frame count. The run emits bounded
telemetry for dispatch, unload, worker queue/parse, apply, LOD, and frame
p50/p95/max. A profile fails if it reports fewer than three crossings, a
superseded deadline, or an unsettled handoff. The smoke timeout remains the
hard deadlock/runaway bound; measured latency and frame tails are tracked as
EX-07 performance evidence rather than hidden by looser traversal pacing.

| Profile | Grid / WRLD | Hard floor entities / draws | Observed entities / draws | Image mean / stddev |
|---------|-------------|------------------------------|---------------------------|---------------------|
| FNV | `0,0` / `WastelandNV` | 2500 / 700 | 4367 / 1229 | 0.2587 / 0.0160 |
| FO3 | `-1,-7` / `MegatonWorld` | 2000 / 700 | 3201 / 1093 | 0.2725 / 0.0547 |
| Oblivion | `0,0` / `Tamriel` | 3500 / 1300 | 5709 / 2355 | 0.3658 / 0.1364 |
| Skyrim SE | `2,-4` / `Tamriel` | 3500 / 500 | 6160 / 947 | 0.2625 / 0.0250 |
| FO4 | `0,0` / `Commonwealth` | 30000 / 12000 | 57102 / 22706 | 0.3267 / 0.1737 |

Texture misses and failed NIF cache entries remain soft, but their exact lists
are retained in each profile's `debug.log` for classification.

For `m41-equip.sh`:

| Check | Class | Threshold (FO4 / Skyrim) | Source |
|-------|-------|--------------------------|--------|
| `bench: entities=N` | hard | 5000 / 1200 | engine `bench:` summary line |
| `bench: draws=N` | hard | 4000 / 700 | engine `bench:` summary line |
| `entities Inventory` count | soft | > 0 | byro-dbg `(N entities)` line |
| `entities EquipmentSlots` count | soft | > 0 | byro-dbg `(N entities)` line |
| `tex.missing` unique count | soft | ≤ 20 / 30 | byro-dbg JSON header |

Thresholds are intentionally below observed values (the 2026-05-08
FO4 baseline saw 10809 entities / 8162 draws) so vanilla mod-load-
order drift doesn't trip false positives.

## Environment

Each script reads game-data paths from environment variables and
falls back to the canonical Steam install paths:

**Modded New Vegas installs** (#8110). Loose files beside the plugin outrank every archive, so
when the install has loose meshes or textures and `BYROREDUX_FNV_DATA` is unset, the FNV gates
and bench scripts read a view under `target/vanilla-fnv/`: links to the official plugins,
archives, music and video only (`lib/fnv_data.sh`; the install is not touched). To test the
modded install, set `BYROREDUX_FNV_DATA` to it. `beam-converter-coverage.sh` refuses a modded
install instead. A `--bench-frames` line ends with `loose_files=N`, the loose files that run saw
(a vanilla install has some too).

| Variable                    | Default                                                                                  |
|-----------------------------|------------------------------------------------------------------------------------------|
| `BYROREDUX_FNV_DATA`        | `/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data`                         |
| `BYROREDUX_FO3_DATA`        | `/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data`                            |
| `BYROREDUX_OBLIVION_DATA`   | `/mnt/data/SteamLibrary/steamapps/common/Oblivion/Data`                                  |
| `BYROREDUX_SKYRIMSE_DATA`     | `/mnt/data/SteamLibrary/steamapps/common/Skyrim Special Edition/Data`                    |
| `BYROREDUX_FO4_DATA`        | `/mnt/data/SteamLibrary/steamapps/common/Fallout 4/Data`                                 |
| `BYROREDUX_STARFIELD_DATA`  | `/mnt/data/SteamLibrary/steamapps/common/Starfield/Data`                                 |
| `BYROREDUX_SMOKE_GAME`      | `skyrim_se` (playable-slice gate title; also the gates' first positional argument)        |
| `BYRO_DEBUG_PORT`           | `9876`                                                                                   |
| `BYROREDUX_SMOKE_FRAMES`    | `30` (static exterior and other smoke bench frames before hold)                           |
| `BYROREDUX_BOUNDARY_FRAMES` | `900` (logical movement/capture frames; boundary settle holds are inserted)               |
| `BYROREDUX_SMOKE_TIMEOUT`   | `240` seconds per exterior profile; the P1 traversal defaults to `360` seconds per wait |
| `BYROREDUX_EXTERIOR_ARTIFACT_DIR` | Fresh `/tmp/byro-exterior-smoke.*` directory retained after the run               |
| `BYROREDUX_TRIGGER_CELL`    | `WhiterunBanneredMare` (cell `m47-triggers.sh` loads; override with a quest dungeon for trigger-volume coverage) |
| `BYROREDUX_QUEST_CELL`      | `WhiterunBanneredMare` (cell loaded by `m43-quest-runtime.sh`)                              |
| `BYROREDUX_QUEST_FORM_ID`   | `0x00022F08` (DA10; quest exercised by the M43.1 runtime smoke)                            |
| `BYROREDUX_QUEST_STAGE`     | `37` (stage assigned by the M43.1 runtime smoke)                                           |
| `BYROREDUX_DAY_NIGHT_GRID`  | `2,-4` (Skyrim Tamriel exterior used by `m34-day-night.sh`)                                |
| `BYROREDUX_BENCH_FRAMES`    | `300` (bench frames — used by `r6a_stale_15_bench.sh`; override to e.g. `10` for validation) |
| `BYROREDUX_REQUIRE_GAME_DATA` | unset (set to `1` to make the Rust real-data tests fail instead of skip — see below) |

## Starting and stopping the engine (#7631)

A harness stops only what it launched, and sends nothing to an engine it did not
launch. Shell gates take both from
[`lib/engine_process.sh`](lib/engine_process.sh), which `lib/fixture.sh`
sources; Python harnesses use [`lib/engine_process.py`](lib/engine_process.py).

- **Check the port before every launch** (`smoke_require_free_port "$PORT"`, or
  `port_refusal(port)`), each port when a run uses several. A taken port is a
  FAIL, reported before anything boots. An engine launched with `--bench-hold`
  exits by itself when it cannot bind; one launched without it runs on with no
  debug server, and `byro-dbg` then reaches whoever holds the port (#7660).
- **Wait for the full `bench-hold: engine held open` notice** (`HELD_NOTICE`),
  or `bench-hold:` with its colon. The refusal an engine prints for a taken port,
  `bench-hold-unavailable: ...`, contains the bare word `bench-hold`.
- **Send commands, `engine.quit` included, only once your own engine is ready**,
  and at cleanup only while it is still alive.
- **Stop the engine with `smoke_stop_engine "$engine_pid"`** (the launch's `$!`)
  in the cleanup trap and between launches. `$!` is usually the `xvfb-run`
  wrapper, so the helper stops the engine under it by process ancestry. Never
  find the engine by who listens on the port: that can be an engine you are
  playing.

`scripts/check-smoke-engine-lifecycle.sh` (run by the playable-smoke contract
check) enforces these. Many gates still stop an engine they launch directly with
their own `kill`.

## Strict mode for the Rust real-data tests (#3850)

The shell gates above already refuse to report a pass they did not earn: a
missing corpus is `SKIP` with exit code 77, and `playable-smoke.yml` promotes
that 77 into `::error::… skipped because $GAME data is unavailable`.

The Rust half of the tree had no equivalent. The universal idiom for a
data-gated Rust test is `#[ignore = "needs <GAME> game data on disk"]` plus an
in-body early `return`, and `#[ignore]` handles the default lane correctly —
but the `--ignored` lane, the *only* lane these tests ever execute in, has no
skip result. libtest records `test … ok`, and without `--nocapture` it swallows
the accompanying `eprintln!`. So on any machine lacking one title's data (that
is, every machine, for at least some titles) an operator reads N passes and
learns nothing about which of them touched a byte of real data.

`BYROREDUX_REQUIRE_GAME_DATA=1` closes that gap. Every game-data resolver in
the workspace calls a local `require_game_data()` before returning "no data";
with the switch set, that call panics instead:

```bash
# ordinary developer lane — absent corpora skip quietly, as before
cargo test -p byroredux-plugin -- --ignored

# authoritative lane — a missing corpus is a failure, not a green tick
BYROREDUX_REQUIRE_GAME_DATA=1 cargo test -p byroredux-plugin -- --ignored
```

Set it in whatever lane is meant to be evidence, exactly as the workflow
promotes exit 77 to an error for the shell gates.

`.github/workflows/real-data-gates.yml` (#3919) is that lane for the NIF
corpus harnesses: nightly, and on `workflow_dispatch` per title or all, on the
`byroredux-game-data` self-hosted runner, one job per title, with
`BYROREDUX_REQUIRE_GAME_DATA=1` set and a post-run check that the title's
test-name filter matched at least one gate. `ci.yml`'s
`cargo test --workspace` never runs an `#[ignore]`d test, so before this
lane `parse_rate_*`, `per_block_baseline_*` and `unknown_ceiling_*` ran only
when someone invoked them by hand — which is how #3918's 296 dropped
`NiSkinPartition` blocks sat on `main` for two days. The same change made
the headline gate's *clean* rate an assertion (`MIN_CLEAN_RATE`, 99.5 %)
rather than a printed aside; the recoverable-rate floor alone counts a
truncated scene as a pass.

Independently, **an explicitly-set `BYROREDUX_<GAME>_DATA` is now binding**.
It previously behaved as advisory: a resolver that found the named path was
not a directory printed "falling back to default" and then read the hardcoded
`/mnt/data/SteamLibrary/...` path anyway, so an operator who pointed the
variable at a modded or DLC-stripped install silently got results from a
different install than the one they named. Naming a non-directory now fails
loudly; leaving the variable unset still falls back to the documented default.
