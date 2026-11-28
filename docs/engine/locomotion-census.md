# Locomotion clip census

**Generated** by `cargo run --release -p byroredux-nif --example locomotion_census -- --write`
(PRD [character-movement](../prd/character-movement.md), MOT-DX-005). Do not edit by hand.

It reads the vanilla base-game, patch and DLC archives of each installed game. It holds file
and bone names, labels, counts, one rounded speed per base-set gait and per-game summaries of
label offsets, and no keys, curves or per-clip timings (MOT-SUP-007). A role comes from a clip's file name, so it says what is named, not
what a behaviour graph plays. "Read" means the engine's own decoder accepts the clip.

## Archives read

| Game | Archives | Humanoid skeleton |
|---|---|---|
| Oblivion | `Oblivion - Meshes.bsa`, `Knights.bsa`, `DLCBattlehornCastle.bsa`, `DLCFrostcrag.bsa`, `DLCHorseArmor.bsa`, `DLCOrrery.bsa`, `DLCShiveringIsles - Meshes.bsa`, `DLCThievesDen.bsa`, `DLCVileLair.bsa` | not needed |
| Fallout 3 | `Fallout - Meshes.bsa`, `Anchorage - Main.bsa`, `BrokenSteel - Main.bsa`, `PointLookout - Main.bsa`, `ThePitt - Main.bsa`, `Zeta - Main.bsa` | not needed |
| Fallout New Vegas | `Fallout - Meshes.bsa`, `Update.bsa`, `DeadMoney - Main.bsa`, `HonestHearts - Main.bsa`, `OldWorldBlues - Main.bsa`, `LonesomeRoad - Main.bsa`, `GunRunnersArsenal - Main.bsa`, `CaravanPack - Main.bsa`, `ClassicPack - Main.bsa`, `MercenaryPack - Main.bsa`, `TribalPack - Main.bsa` | not needed |
| Skyrim LE | `Skyrim - Animations.bsa` | decoded |
| Skyrim SE | `Skyrim - Animations.bsa` | decoded |
| Fallout 4 | `Fallout4 - Animations.ba2`, `DLCRobot - Main.ba2`, `DLCworkshop01 - Main.ba2`, `DLCCoast - Main.ba2`, `DLCworkshop02 - Main.ba2`, `DLCworkshop03 - Main.ba2`, `DLCNukaWorld - Main.ba2` | decoded |
| Fallout 76 | `SeventySix - Animations.ba2` | not decoded: COM tracks unchecked |
| Starfield | `Starfield - Animations.ba2`, `ShatteredSpace - Main01.ba2` | not needed |

## Base set by role

| Game | Base set | gait cycle | turn | start | stop | reversal | airborne | no role |
|---|---|---|---|---|---|---|---|---|
| Oblivion | `characters/_male/` `walk*`, `jump*` | 8 | 2 | 0 | 0 | 0 | 3 | 0 |
| Fallout 3 | `characters/_male/locomotion/male/mt*`, `locomotion/mtturn*`, `_male/mtjump*` | 8 | 2 | 0 | 0 | 0 | 10 | 0 |
| Fallout New Vegas | `characters/_male/locomotion/male/mt*`, `locomotion/mtturn*`, `_male/mtjump*` | 8 | 2 | 0 | 0 | 0 | 10 | 0 |
| Skyrim LE | `actors/character/animations/` `male/mt_{walk,run,sprint}*`, `male/npc_turn*`, `mt_turn*`, `mt_jump*` | 17 | 10 | 4 | 0 | 0 | 12 | 0 |
| Skyrim SE | `actors/character/animations/` `male/mt_{walk,run,sprint}*`, `male/npc_turn*`, `mt_turn*`, `mt_jump*` | 17 | 10 | 4 | 0 | 0 | 12 | 0 |
| Fallout 4 | `actors/character/animations/mt/neutral/` | 4 | 12 | 14 | 9 | 4 | 11 | 160 |
| Fallout 76 | `actors/character/animations/mt/neutral/` | 30 | 12 | 14 | 9 | 4 | 16 | 167 |
| Starfield | `actors/human/animations/melee/unarmed/relaxed_*` | 12 | 6 | 16 | 32 | 6 | 1 | 99 |

## Gait cycles: what each carries

A footfall label names a foot's step; a sync label alone does not count.

| Game | Read | With a footfall label | With a displacement source | With a `Blend` key |
|---|---|---|---|---|
| Oblivion | 8 / 8 | 8 / 8 | 8 / 8 | 0 / 8 |
| Fallout 3 | 8 / 8 | 8 / 8 | 8 / 8 | 8 / 8 |
| Fallout New Vegas | 8 / 8 | 8 / 8 | 8 / 8 | 8 / 8 |
| Skyrim LE | 17 / 17 | 17 / 17 | 0 / 17 | 0 / 17 |
| Skyrim SE | 17 / 17 | 17 / 17 | 0 / 17 | 0 / 17 |
| Fallout 4 | 4 / 4 | 4 / 4 | 4 / 4 | 0 / 4 |
| Fallout 76 | 0 / 30 | 0 / 30 | 0 / 30 | 0 / 30 |
| Starfield | 0 / 12 | 0 / 12 | 0 / 12 | 0 / 12 |

## All base-set locomotion clips: displacement source

A source counts when the clip's net horizontal travel is at least one game unit. A small travel
on a root or COM track may be a shift of weight and not locomotion.

| Game | Role | accumulation root | extracted motion | root or COM track | none read | not read | with a footfall label |
|---|---|---|---|---|---|---|---|
| Oblivion | gait cycle | 8 | 0 | 0 | 0 | 0 | 8 |
| Oblivion | turn | 0 | 0 | 0 | 2 | 0 | 0 |
| Oblivion | airborne | 0 | 0 | 0 | 3 | 0 | 1 |
| Fallout 3 | gait cycle | 8 | 0 | 0 | 0 | 0 | 8 |
| Fallout 3 | turn | 0 | 0 | 0 | 2 | 0 | 0 |
| Fallout 3 | airborne | 5 | 0 | 0 | 5 | 0 | 4 |
| Fallout New Vegas | gait cycle | 8 | 0 | 0 | 0 | 0 | 8 |
| Fallout New Vegas | turn | 0 | 0 | 0 | 2 | 0 | 2 |
| Fallout New Vegas | airborne | 5 | 0 | 0 | 5 | 0 | 4 |
| Skyrim LE | gait cycle | 0 | 0 | 0 | 17 | 0 | 17 |
| Skyrim LE | turn | 0 | 0 | 0 | 10 | 0 | 0 |
| Skyrim LE | start | 0 | 0 | 1 | 3 | 0 | 0 |
| Skyrim LE | airborne | 0 | 0 | 9 | 3 | 0 | 0 |
| Skyrim SE | gait cycle | 0 | 0 | 0 | 17 | 0 | 17 |
| Skyrim SE | turn | 0 | 0 | 0 | 10 | 0 | 0 |
| Skyrim SE | start | 0 | 0 | 1 | 3 | 0 | 0 |
| Skyrim SE | airborne | 0 | 0 | 9 | 3 | 0 | 0 |
| Fallout 4 | gait cycle | 0 | 4 | 0 | 0 | 0 | 4 |
| Fallout 4 | turn | 0 | 0 | 0 | 12 | 0 | 2 |
| Fallout 4 | start | 0 | 14 | 0 | 0 | 0 | 14 |
| Fallout 4 | stop | 0 | 8 | 1 | 0 | 0 | 9 |
| Fallout 4 | reversal | 0 | 4 | 0 | 0 | 0 | 4 |
| Fallout 4 | airborne | 0 | 5 | 5 | 1 | 0 | 7 |
| Fallout 76 | gait cycle | 0 | 0 | 0 | 0 | 30 | 0 |
| Fallout 76 | turn | 0 | 0 | 0 | 0 | 12 | 0 |
| Fallout 76 | start | 0 | 0 | 0 | 0 | 14 | 0 |
| Fallout 76 | stop | 0 | 0 | 0 | 0 | 9 | 0 |
| Fallout 76 | reversal | 0 | 0 | 0 | 0 | 4 | 0 |
| Fallout 76 | airborne | 0 | 0 | 0 | 0 | 16 | 0 |
| Starfield | gait cycle | 0 | 0 | 0 | 0 | 12 | 0 |
| Starfield | turn | 0 | 0 | 0 | 0 | 6 | 0 |
| Starfield | start | 0 | 0 | 0 | 0 | 16 | 0 |
| Starfield | stop | 0 | 0 | 0 | 0 | 32 | 0 |
| Starfield | reversal | 0 | 0 | 0 | 0 | 6 | 0 |
| Starfield | airborne | 0 | 0 | 0 | 0 | 1 | 0 |

## Base-set clips one by one

Clips the engine can read. A speed is given for gait cycles only: the horizontal travel of the
displacement source over the clip's length, in game units a second, before any playback-rate
scale.

| Game | Clip | Role | Speed | Displacement | Footfall and sync labels |
|---|---|---|---|---|---|
| Oblivion | `walkbackward` | gait cycle | 109 | accumulation root | Enum: Left, Enum: Right |
| Oblivion | `walkfastbackward` | gait cycle | 320 | accumulation root | Enum: Left, Enum: Right |
| Oblivion | `walkfastforward` | gait cycle | 320 | accumulation root | Enum: Left, Enum: Right |
| Oblivion | `walkfastleft` | gait cycle | 250 | accumulation root | Enum: Left, Enum: Right |
| Oblivion | `walkfastright` | gait cycle | 250 | accumulation root | Enum: Left, Enum: Right |
| Oblivion | `walkforward` | gait cycle | 109 | accumulation root | Enum: Left, Enum: Right |
| Oblivion | `walkleft` | gait cycle | 81 | accumulation root | Enum: Left, Enum: Right |
| Oblivion | `walkright` | gait cycle | 81 | accumulation root | Enum: Left, Enum: Right |
| Oblivion | `walkturnleft` | turn | - | none read | - |
| Oblivion | `walkturnright` | turn | - | none read | - |
| Oblivion | `jumpland` | airborne | - | none read | Enum: Left, Enum: Right |
| Oblivion | `jumploop` | airborne | - | none read | - |
| Oblivion | `jumpstart` | airborne | - | none read | - |
| Fallout 3 | `mtbackward` | gait cycle | 67 | accumulation root | Enum: Left, Enum: Right |
| Fallout 3 | `mtfastbackward` | gait cycle | 282 | accumulation root | Enum: Left, Enum: Right |
| Fallout 3 | `mtfastforward` | gait cycle | 354 | accumulation root | Enum: Left, Enum: Right |
| Fallout 3 | `mtfastleft` | gait cycle | 354 | accumulation root | Enum: Left, Enum: Right |
| Fallout 3 | `mtfastright` | gait cycle | 354 | accumulation root | Enum: Left, Enum: Right |
| Fallout 3 | `mtforward` | gait cycle | 85 | accumulation root | Enum: Left, Enum: Right |
| Fallout 3 | `mtleft` | gait cycle | 68 | accumulation root | Enum: Left, Enum: Right |
| Fallout 3 | `mtright` | gait cycle | 68 | accumulation root | Enum: Left, Enum: Right |
| Fallout 3 | `mtturnleft` | turn | - | none read | - |
| Fallout 3 | `mtturnright` | turn | - | none read | - |
| Fallout 3 | `mtjumpland` | airborne | - | none read | - |
| Fallout 3 | `mtjumplandbackward` | airborne | - | accumulation root | Enum: Left, Enum: Right |
| Fallout 3 | `mtjumplandforward` | airborne | - | accumulation root | Enum: Left, Enum: Right |
| Fallout 3 | `mtjumplandleft` | airborne | - | accumulation root | Enum: Left, Enum: Right |
| Fallout 3 | `mtjumplandright` | airborne | - | accumulation root | Enum: Left, Enum: Right |
| Fallout 3 | `mtjumploop` | airborne | - | accumulation root | - |
| Fallout 3 | `mtjumploopbackward` | airborne | - | none read | - |
| Fallout 3 | `mtjumploopforward` | airborne | - | none read | - |
| Fallout 3 | `mtjumploopleft` | airborne | - | none read | - |
| Fallout 3 | `mtjumploopright` | airborne | - | none read | - |
| Fallout New Vegas | `mtbackward` | gait cycle | 67 | accumulation root | Enum: Left, Enum: Right |
| Fallout New Vegas | `mtfastbackward` | gait cycle | 282 | accumulation root | Enum: Left, Enum: Right |
| Fallout New Vegas | `mtfastforward` | gait cycle | 354 | accumulation root | Enum: Left, Enum: Right |
| Fallout New Vegas | `mtfastleft` | gait cycle | 354 | accumulation root | Enum: Left, Enum: Right |
| Fallout New Vegas | `mtfastright` | gait cycle | 354 | accumulation root | Enum: Left, Enum: Right |
| Fallout New Vegas | `mtforward` | gait cycle | 85 | accumulation root | Enum: Left, Enum: Right |
| Fallout New Vegas | `mtleft` | gait cycle | 87 | accumulation root | Enum: Left, Enum: Right |
| Fallout New Vegas | `mtright` | gait cycle | 86 | accumulation root | Enum: Left, Enum: Right |
| Fallout New Vegas | `mtturnleft` | turn | - | none read | Enum: Left, Enum: Right |
| Fallout New Vegas | `mtturnright` | turn | - | none read | Enum: Left |
| Fallout New Vegas | `mtjumpland` | airborne | - | none read | - |
| Fallout New Vegas | `mtjumplandbackward` | airborne | - | accumulation root | Enum: Left, Enum: Right |
| Fallout New Vegas | `mtjumplandforward` | airborne | - | accumulation root | Enum: Left, Enum: Right |
| Fallout New Vegas | `mtjumplandleft` | airborne | - | accumulation root | Enum: Left, Enum: Right |
| Fallout New Vegas | `mtjumplandright` | airborne | - | accumulation root | Enum: Left, Enum: Right |
| Fallout New Vegas | `mtjumploop` | airborne | - | accumulation root | - |
| Fallout New Vegas | `mtjumploopbackward` | airborne | - | none read | - |
| Fallout New Vegas | `mtjumploopforward` | airborne | - | none read | - |
| Fallout New Vegas | `mtjumploopleft` | airborne | - | none read | - |
| Fallout New Vegas | `mtjumploopright` | airborne | - | none read | - |
| Skyrim LE | `mt_runbackward` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_runbackwardleft` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_runbackwardright` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_runforward` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_runforwardleft` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_runforwardright` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_runleft` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_runright` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_sprintforward` | gait cycle | - | none read | FootSprintLeft, FootSprintRight |
| Skyrim LE | `mt_walkbackward` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_walkbackwardleft` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_walkbackwardright` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_walkforward` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_walkforwardleft` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_walkforwardright` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_walkleft` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_walkright` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim LE | `mt_turnleft180` | turn | - | none read | - |
| Skyrim LE | `mt_turnleft360` | turn | - | none read | - |
| Skyrim LE | `mt_turnleft60` | turn | - | none read | - |
| Skyrim LE | `mt_turnright180` | turn | - | none read | - |
| Skyrim LE | `mt_turnright360` | turn | - | none read | - |
| Skyrim LE | `mt_turnright60` | turn | - | none read | - |
| Skyrim LE | `npc_turnleft180` | turn | - | none read | - |
| Skyrim LE | `npc_turnleft90` | turn | - | none read | - |
| Skyrim LE | `npc_turnright180` | turn | - | none read | - |
| Skyrim LE | `npc_turnright90` | turn | - | none read | - |
| Skyrim LE | `npc_turntowalkleft180` | start | - | none read | - |
| Skyrim LE | `npc_turntowalkleft90` | start | - | none read | - |
| Skyrim LE | `npc_turntowalkright180` | start | - | root or COM track | - |
| Skyrim LE | `npc_turntowalkright90` | start | - | none read | - |
| Skyrim LE | `mt_jump` | airborne | - | root or COM track | - |
| Skyrim LE | `mt_jumpfall` | airborne | - | none read | - |
| Skyrim LE | `mt_jumpfallleft` | airborne | - | none read | - |
| Skyrim LE | `mt_jumpfallright` | airborne | - | none read | - |
| Skyrim LE | `mt_jumpfast` | airborne | - | root or COM track | - |
| Skyrim LE | `mt_jumpfastleft` | airborne | - | root or COM track | - |
| Skyrim LE | `mt_jumpfastright` | airborne | - | root or COM track | - |
| Skyrim LE | `mt_jumpland` | airborne | - | root or COM track | - |
| Skyrim LE | `mt_jumplandleft` | airborne | - | root or COM track | - |
| Skyrim LE | `mt_jumplandright` | airborne | - | root or COM track | - |
| Skyrim LE | `mt_jumpleft` | airborne | - | root or COM track | - |
| Skyrim LE | `mt_jumpright` | airborne | - | root or COM track | - |
| Skyrim SE | `mt_runbackward` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_runbackwardleft` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_runbackwardright` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_runforward` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_runforwardleft` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_runforwardright` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_runleft` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_runright` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_sprintforward` | gait cycle | - | none read | FootSprintLeft, FootSprintRight |
| Skyrim SE | `mt_walkbackward` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_walkbackwardleft` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_walkbackwardright` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_walkforward` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_walkforwardleft` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_walkforwardright` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_walkleft` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_walkright` | gait cycle | - | none read | FootLeft, FootRight |
| Skyrim SE | `mt_turnleft180` | turn | - | none read | - |
| Skyrim SE | `mt_turnleft360` | turn | - | none read | - |
| Skyrim SE | `mt_turnleft60` | turn | - | none read | - |
| Skyrim SE | `mt_turnright180` | turn | - | none read | - |
| Skyrim SE | `mt_turnright360` | turn | - | none read | - |
| Skyrim SE | `mt_turnright60` | turn | - | none read | - |
| Skyrim SE | `npc_turnleft180` | turn | - | none read | - |
| Skyrim SE | `npc_turnleft90` | turn | - | none read | - |
| Skyrim SE | `npc_turnright180` | turn | - | none read | - |
| Skyrim SE | `npc_turnright90` | turn | - | none read | - |
| Skyrim SE | `npc_turntowalkleft180` | start | - | none read | - |
| Skyrim SE | `npc_turntowalkleft90` | start | - | none read | - |
| Skyrim SE | `npc_turntowalkright180` | start | - | root or COM track | - |
| Skyrim SE | `npc_turntowalkright90` | start | - | none read | - |
| Skyrim SE | `mt_jump` | airborne | - | root or COM track | - |
| Skyrim SE | `mt_jumpfall` | airborne | - | none read | - |
| Skyrim SE | `mt_jumpfallleft` | airborne | - | none read | - |
| Skyrim SE | `mt_jumpfallright` | airborne | - | none read | - |
| Skyrim SE | `mt_jumpfast` | airborne | - | root or COM track | - |
| Skyrim SE | `mt_jumpfastleft` | airborne | - | root or COM track | - |
| Skyrim SE | `mt_jumpfastright` | airborne | - | root or COM track | - |
| Skyrim SE | `mt_jumpland` | airborne | - | root or COM track | - |
| Skyrim SE | `mt_jumplandleft` | airborne | - | root or COM track | - |
| Skyrim SE | `mt_jumplandright` | airborne | - | root or COM track | - |
| Skyrim SE | `mt_jumpleft` | airborne | - | root or COM track | - |
| Skyrim SE | `mt_jumpright` | airborne | - | root or COM track | - |
| Fallout 4 | `jogforward` | gait cycle | 225 | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `runforward` | gait cycle | 373 | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `sprintforward` | gait cycle | 500 | extracted motion | FootSprintLeft, FootSprintRight, SyncLeft, SyncRight |
| Fallout 4 | `walkforward` | gait cycle | 92 | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `turninplaceleft180` | turn | - | none read | - |
| Fallout 4 | `turninplaceleft180_fast` | turn | - | none read | - |
| Fallout 4 | `turninplaceleft45` | turn | - | none read | - |
| Fallout 4 | `turninplaceleft45_fast` | turn | - | none read | - |
| Fallout 4 | `turninplaceleft90` | turn | - | none read | - |
| Fallout 4 | `turninplaceleft90_fast` | turn | - | none read | - |
| Fallout 4 | `turninplaceright180` | turn | - | none read | FootLeft, FootRight |
| Fallout 4 | `turninplaceright180_fast` | turn | - | none read | FootLeft, FootRight |
| Fallout 4 | `turninplaceright45` | turn | - | none read | - |
| Fallout 4 | `turninplaceright45_fast` | turn | - | none read | - |
| Fallout 4 | `turninplaceright90` | turn | - | none read | - |
| Fallout 4 | `turninplaceright90_fast` | turn | - | none read | - |
| Fallout 4 | `stand_to_run` | start | - | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `stand_to_run_l180` | start | - | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `stand_to_run_l30` | start | - | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `stand_to_run_l90` | start | - | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `stand_to_run_r180` | start | - | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `stand_to_run_r30` | start | - | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `stand_to_run_r90` | start | - | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `stand_to_walk` | start | - | extracted motion | FootRight, SyncRight |
| Fallout 4 | `stand_to_walk_l180` | start | - | extracted motion | FootLeft, FootRight, SyncRight |
| Fallout 4 | `stand_to_walk_l30` | start | - | extracted motion | FootRight, SyncRight |
| Fallout 4 | `stand_to_walk_l90` | start | - | extracted motion | FootLeft, FootRight, SyncRight |
| Fallout 4 | `stand_to_walk_r180` | start | - | extracted motion | FootLeft, FootRight, SyncLeft |
| Fallout 4 | `stand_to_walk_r30` | start | - | extracted motion | FootRight, SyncRight |
| Fallout 4 | `stand_to_walk_r90` | start | - | extracted motion | FootLeft, FootRight, SyncLeft |
| Fallout 4 | `run_to_stand` | stop | - | root or COM track | FootLeft, FootRight |
| Fallout 4 | `walk_to_stand` | stop | - | extracted motion | FootLeft, FootRight, SyncLeft |
| Fallout 4 | `walk_to_stand_l180` | stop | - | extracted motion | FootLeft, FootRight, SyncRight |
| Fallout 4 | `walk_to_stand_l45` | stop | - | extracted motion | FootLeft, FootRight, SyncRight |
| Fallout 4 | `walk_to_stand_l90` | stop | - | extracted motion | FootLeft, FootRight, SyncRight |
| Fallout 4 | `walk_to_stand_r` | stop | - | extracted motion | FootLeft, FootRight, SyncRight |
| Fallout 4 | `walk_to_stand_r180` | stop | - | extracted motion | FootLeft, FootRight, SyncLeft |
| Fallout 4 | `walk_to_stand_r45` | stop | - | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `walk_to_stand_r90` | stop | - | extracted motion | FootLeft, FootRight, SyncLeft |
| Fallout 4 | `run_to_run_l180` | reversal | - | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `run_to_run_r180` | reversal | - | extracted motion | FootLeft, FootRight, SyncRight |
| Fallout 4 | `walk_to_walk_l180` | reversal | - | extracted motion | FootLeft, FootRight, SyncLeft |
| Fallout 4 | `walk_to_walk_r180` | reversal | - | extracted motion | FootLeft, FootRight, SyncRight |
| Fallout 4 | `jumpimpactland` | airborne | - | root or COM track | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `jumpinplace` | airborne | - | root or COM track | - |
| Fallout 4 | `jumpinplacefall` | airborne | - | root or COM track | - |
| Fallout 4 | `jumpinplaceland` | airborne | - | root or COM track | FootLeft, FootRight |
| Fallout 4 | `jumprun` | airborne | - | extracted motion | FootLeft, SyncLeft |
| Fallout 4 | `jumprunfall` | airborne | - | root or COM track | - |
| Fallout 4 | `jumprunimpactland` | airborne | - | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `jumprunland` | airborne | - | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |
| Fallout 4 | `jumpwalk` | airborne | - | extracted motion | FootLeft, SyncLeft |
| Fallout 4 | `jumpwalkfall` | airborne | - | none read | - |
| Fallout 4 | `jumpwalkland` | airborne | - | extracted motion | FootLeft, FootRight, SyncLeft, SyncRight |

## Other labels on base-set locomotion clips

Digits are shown as `N`. The count is the number of clips that carry the label.

| Game | Labels |
|---|---|
| Oblivion | `end` 13, `m:L` 8, `m:R` 8, `start` 13 |
| Fallout 3 | `Blend: N` 10, `Blend:N` 10, `end` 20, `m:L` 8, `m:R` 8, `start` 20 |
| Fallout New Vegas | `-GlobalRatio N -GlobalCompressFloats true -GlobalDontCompress false` 1, `-GlobalRatio N -GlobalCompressFloats true -GlobalDontCompress true` 4, `Blend: N` 4, `Blend:N` 14, `Enum: ArmorRun` 3, `Enum: ArmorWalk` 5, `Enum: FoleyRun` 3, `Enum: FoleyWalk` 5, `end` 20, `m:L` 3, `m:R` 3, `start` 20 |
| Skyrim LE | - |
| Skyrim SE | - |
| Fallout 4 | `JumpDown` 5, `JumpUp` 3, `NNextClip` 18, `PathTweenerEnd` 22, `PathTweenerStart` 20, `jumpEndToRun` 1, `startAllowRotation` 18 |
| Fallout 76 | - |
| Starfield | - |

## Every actor clip: what the engine reads

| Game | Humanoid clips read | Other actor clips read |
|---|---|---|
| Oblivion | 860 / 860 | 1467 / 1467 |
| Fallout 3 | 2028 / 2028 | 1031 / 1031 |
| Fallout New Vegas | 2551 / 2551 | 1414 / 1414 |
| Skyrim LE | 2235 / 2235 | 1939 / 1939 |
| Skyrim SE | 2609 / 2610 | 2510 / 2510 |
| Fallout 4 | 8339 / 8339 | 7078 / 7081 |
| Fallout 76 | 0 / 9394 | 0 / 10656 |
| Starfield | 0 / 15200 | 0 / 3049 |

| Game | Why a clip was not read | Clips |
|---|---|---|
| Skyrim SE | HKX object class 'hkaSplineCompressedAnimation' is missing | 1 |
| Fallout 4 | HKX object class 'hkaSplineCompressedAnimation' is missing | 2 |
| Fallout 4 | unsupported HKX layout: lossless clip with per-track flags | 1 |
| Fallout 76 | not a Havok binary packfile | 20050 |
| Starfield | no reader for `.af` | 18249 |

## Slope and stair names

Actor clips whose path names a slope, uphill, downhill, incline or stair.

| Game | Matching clips |
|---|---|
| Oblivion | none |
| Fallout 3 | none |
| Fallout New Vegas | none |
| Skyrim LE | none |
| Skyrim SE | none |
| Fallout 4 | none |
| Fallout 76 | none |
| Starfield | none |

## Climbing names

Actor clips whose path names a climb, vault, mantle, ladder or traversal, or going over or
up a wall. A name match is a candidate, not proof that the clip climbs.

### Oblivion (0)

None.

### Fallout 3 (10)

| Directory | Clips |
|---|---|
| `meshes/characters/_male/idleanims` | `dlc04climboverhalfdoor`, `dlc04climbupladder`, `dlc05sallyclimboutofwindow`, `dlcanchclimbingcliffcanyon`, `dlcanchclimbtrenchwall`, `dlcpittclimbingdownbuilding` |
| `meshes/creatures/libertyprime/idleanims` | `dlc03libertyprimeclimbdown`, `dlc03libertyprimeclimbdown1of2`, `dlc03libertyprimeclimbdown2of2`, `dlc03libertyprimeclimbdown2of2accum` |

### Fallout New Vegas (11)

| Directory | Clips |
|---|---|
| `meshes/characters/_male/idleanims` | `dlc04climboverhalfdoor`, `dlc04climbupladder`, `dlc05sallyclimboutofwindow`, `dlcanchclimbingcliffcanyon`, `dlcanchclimbtrenchwall`, `dlcpittclimbingdownbuilding`, `specialidle_nvdlc02climbingdown` |
| `meshes/creatures/nvsporecarrier/idleanims` | `specialidle_climb`, `specialidle_climbbip`, `specialidle_climbbipalt`, `specialidle_climbelevator` |

### Skyrim LE (3)

| Directory | Clips |
|---|---|
| `meshes/actors/dragon/animations` | `mtascend_climb`, `mtascend_climbbankleft`, `mtascend_climbbankright` |

### Skyrim SE (3)

| Directory | Clips |
|---|---|
| `meshes/actors/dragon/animations` | `mtascend_climb`, `mtascend_climbbankleft`, `mtascend_climbbankright` |

### Fallout 4 (41)

| Directory | Clips |
|---|---|
| `meshes/actors/character/animations` | `rifleidlereadykneelrightvault48`, `rifleidlereadykneelrightvault48forward20`, `rifleidlereadykneelrightvault64`, `rifleidlereadykneelrightvault64forward20`, `rifleidlereadykneelrightvault64nonsneak`, `rifleidlereadykneelrightvault64nonsneakforward20`, `rifleidlereadykneelrightvault80`, `rifleidlereadykneelrightvault80forward20` |
| `meshes/actors/character/animations/synth` | `rifleidlereadykneelrightvault48`, `rifleidlereadykneelrightvault48forward20`, `rifleidlereadykneelrightvault64`, `rifleidlereadykneelrightvault64forward20`, `rifleidlereadykneelrightvault80` |
| `meshes/actors/character/animations/weapon/gripriflestraight` | `rifleidlereadykneelrightvault48`, `rifleidlereadykneelrightvault48forward20`, `rifleidlereadykneelrightvault64`, `rifleidlereadykneelrightvault64forward20`, `rifleidlereadykneelrightvault64nonsneak`, `rifleidlereadykneelrightvault64nonsneakforward20`, `rifleidlereadykneelrightvault80`, `rifleidlereadykneelrightvault80forward20` |
| `meshes/actors/character/animations/weapon/gripriflestraight/synth` | `rifleidlereadykneelrightvault48`, `rifleidlereadykneelrightvault48forward20`, `rifleidlereadykneelrightvault64`, `rifleidlereadykneelrightvault64forward20` |
| `meshes/actors/character/animations/weapon/pistol` | `rifleidlereadykneelrightvault48`, `rifleidlereadykneelrightvault48forward20`, `rifleidlereadykneelrightvault64`, `rifleidlereadykneelrightvault64forward20`, `rifleidlereadykneelrightvault64nonsneak`, `rifleidlereadykneelrightvault64nonsneakforward20`, `rifleidlereadykneelrightvault80`, `rifleidlereadykneelrightvault80forward20` |
| `meshes/actors/character/animations/weapon/pistol/synth` | `rifleidlereadykneelrightvault48`, `rifleidlereadykneelrightvault48forward20`, `rifleidlereadykneelrightvault64`, `rifleidlereadykneelrightvault64forward20`, `rifleidlereadykneelrightvault80` |
| `meshes/actors/deathclaw/animations/ambush/climboverwall` | `ambush` |
| `meshes/actors/feralghoul/animations/ambush/crawlupwall` | `ambush` |
| `meshes/actors/feralghoul/animations/ambush/overwallambush` | `ambush` |

### Fallout 76 (51)

| Directory | Clips |
|---|---|
| `meshes/actors/character/animations` | `rifleidlereadykneelrightvault48`, `rifleidlereadykneelrightvault48forward20`, `rifleidlereadykneelrightvault64`, `rifleidlereadykneelrightvault64forward20`, `rifleidlereadykneelrightvault64nonsneak`, `rifleidlereadykneelrightvault64nonsneakforward20`, `rifleidlereadykneelrightvault80`, `rifleidlereadykneelrightvault80forward20` |
| `meshes/actors/character/animations/weapon/gripbird` | `rifleidlereadykneelrightvault48`, `rifleidlereadykneelrightvault48forward20`, `rifleidlereadykneelrightvault64`, `rifleidlereadykneelrightvault64forward20`, `rifleidlereadykneelrightvault64nonsneak`, `rifleidlereadykneelrightvault64nonsneakforward20`, `rifleidlereadykneelrightvault80`, `rifleidlereadykneelrightvault80forward20` |
| `meshes/actors/character/animations/weapon/griprifleshort` | `rifleidlereadykneelrightvault48`, `rifleidlereadykneelrightvault48forward20`, `rifleidlereadykneelrightvault64`, `rifleidlereadykneelrightvault64forward20`, `rifleidlereadykneelrightvault64nonsneak`, `rifleidlereadykneelrightvault64nonsneakforward20`, `rifleidlereadykneelrightvault80`, `rifleidlereadykneelrightvault80forward20` |
| `meshes/actors/character/animations/weapon/gripriflestraight` | `rifleidlereadykneelrightvault48`, `rifleidlereadykneelrightvault48forward20`, `rifleidlereadykneelrightvault64`, `rifleidlereadykneelrightvault64forward20`, `rifleidlereadykneelrightvault64nonsneak`, `rifleidlereadykneelrightvault64nonsneakforward20`, `rifleidlereadykneelrightvault80`, `rifleidlereadykneelrightvault80forward20` |
| `meshes/actors/character/animations/weapon/pistol` | `rifleidlereadykneelrightvault48`, `rifleidlereadykneelrightvault48forward20`, `rifleidlereadykneelrightvault64`, `rifleidlereadykneelrightvault64forward20`, `rifleidlereadykneelrightvault64nonsneak`, `rifleidlereadykneelrightvault64nonsneakforward20`, `rifleidlereadykneelrightvault80`, `rifleidlereadykneelrightvault80forward20` |
| `meshes/actors/deathclaw/animations/ambush/climboverwall` | `ambush` |
| `meshes/actors/feralghoul/animations/ambush/crawlupwall` | `ambush` |
| `meshes/actors/feralghoul/animations/ambush/overwallambush` | `ambush` |
| `meshes/actors/scorched/animations/ranged` | `rifleidlereadykneelleftvault64nonsneak`, `rifleidlereadykneelleftvault64nonsneakforward20`, `rifleidlereadykneelleftvault80`, `rifleidlereadykneelleftvault80forward20`, `rifleidlereadykneelrightvault64nonsneak`, `rifleidlereadykneelrightvault64nonsneakforward20`, `rifleidlereadykneelrightvault80`, `rifleidlereadykneelrightvault80forward20` |

### Starfield (121)

| Directory | Clips |
|---|---|
| `meshes/actors/bipeda/animations` | `jumptraversal` |
| `meshes/actors/hexapoda/animations` | `jumptraversal` |
| `meshes/actors/hoppera/animations` | `jumptraversal` |
| `meshes/actors/human/_1stperson/animations/gun/gripcompact` | `mantle`, `mantlelow`, `mantletogether` |
| `meshes/actors/human/_1stperson/animations/gun/gripextended` | `mantle`, `mantlelow`, `mantletogether` |
| `meshes/actors/human/_1stperson/animations/gun/gripextendedlow` | `mantle`, `mantlelow`, `mantletogether` |
| `meshes/actors/human/_1stperson/animations/gun/gripextendedvertical` | `mantle`, `mantlelow`, `mantletogether` |
| `meshes/actors/human/_1stperson/animations/gun/gripheavy` | `mantle`, `mantlelow`, `mantletogether` |
| `meshes/actors/human/_1stperson/animations/gun/grippistol` | `mantle`, `mantlelow`, `mantletogether` |
| `meshes/actors/human/_1stperson/animations/melee/common` | `mantle`, `mantlelow`, `mantletogether` |
| `meshes/actors/human/_1stperson/animations/melee/onehanded` | `mantle`, `mantlelow`, `mantletogether` |
| `meshes/actors/human/_1stperson/animations/melee/onehanded/knife` | `mantle`, `mantlelow`, `mantletogether` |
| `meshes/actors/human/animations/common` | `ladder_climbdown_lefthand`, `ladder_climbdown_righthand`, `ladder_climbup_lefthand`, `ladder_climbup_righthand`, `ladder_dismount_bottom_lefthand`, `ladder_dismount_bottom_righthand`, `ladder_dismount_left_lefthand`, `ladder_dismount_left_righthand`, `ladder_dismount_right_lefthand`, `ladder_dismount_right_righthand`, `ladder_dismount_top_lefthand`, `ladder_dismount_top_righthand`, `ladder_mount_bottom`, `ladder_mount_left`, `ladder_mount_right`, `ladder_mount_top`, `traversal_pressbutton` |
| `meshes/actors/human/animations/furniture/shipladder/player` | `activate` |
| `meshes/actors/human/animations/furniture/videoonlyladder` | `enterfromstand`, `exittostand`, `idle` |
| `meshes/actors/human/animations/gun/common` | `mantle` |
| `meshes/actors/human/animations/gun/gripheavy` | `jumptraversal`, `relaxed_jumptraversal`, `traversal_80cm_runforward`, `traversal_pressbutton` |
| `meshes/actors/human/animations/gun/gripheavy/female` | `jumptraversal`, `relaxed_jumptraversal` |
| `meshes/actors/human/animations/gun/gripheavy/player` | `mantle`, `mantlelow` |
| `meshes/actors/human/animations/gun/grippistol` | `jumptraversal`, `relaxed_jumptraversal`, `traversal_80cm_runforward`, `traversal_pressbutton` |
| `meshes/actors/human/animations/gun/grippistol/female` | `relaxed_jumptraversal`, `traversal_pressbutton` |
| `meshes/actors/human/animations/gun/grippistol/pirate` | `jumptraversal`, `relaxed_jumptraversal`, `traversal_80cm_runforward`, `traversal_pressbutton` |
| `meshes/actors/human/animations/gun/grippistol/player` | `mantle`, `mantlelow` |
| `meshes/actors/human/animations/gun/griprifle` | `jumptraversal`, `relaxed_jumptraversal`, `traversal_80cm_runforward`, `traversal_pressbutton` |
| `meshes/actors/human/animations/gun/griprifle/female` | `jumptraversal`, `relaxed_jumptraversal` |
| `meshes/actors/human/animations/gun/griprifle/pirate` | `jumptraversal`, `relaxed_jumptraversal` |
| `meshes/actors/human/animations/gun/griprifle/player` | `mantle`, `mantlelow` |
| `meshes/actors/human/animations/melee/onehanded` | `jumptraversal`, `relaxed_jumptraversal` |
| `meshes/actors/human/animations/melee/onehanded/female` | `jumptraversal`, `relaxed_jumptraversal`, `traversal_pressbutton` |
| `meshes/actors/human/animations/melee/onehanded/pirate` | `jumptraversal`, `relaxed_jumptraversal`, `traversal_pressbutton` |
| `meshes/actors/human/animations/melee/onehanded/player` | `mantle`, `mantlelow` |
| `meshes/actors/human/animations/melee/unarmed` | `jumptraversal`, `mantle`, `relaxed_jumptraversal`, `traversal_pressbutton`, `traversal_pulllever` |
| `meshes/actors/human/animations/melee/unarmed/female` | `jumptraversal`, `traversal_pressbutton`, `traversal_pulllever` |
| `meshes/actors/human/animations/melee/unarmed/pirate` | `jumptraversal`, `relaxed_jumptraversal`, `traversal_pressbutton` |
| `meshes/actors/human/animations/melee/unarmed/player` | `mantle`, `mantlelow` |
| `meshes/actors/human/animations/scenes/video_2021` | `video_2021_ladderdismount_righthand`, `video_2021_laddermount` |
| `meshes/actors/human/animations/scenes/video_2021/ladderfurn` | `enterfromstand`, `exittostand`, `idle` |
| `meshes/actors/mantida/animations` | `jumptraversal` |
| `meshes/actors/modela/animations` | `jumptraversal`, `traversal_door` |
| `meshes/actors/models/animations` | `jumptraversal` |
| `meshes/actors/modelt/animations` | `traversal_door` |
| `meshes/actors/octopedea/animations` | `jumptraversal` |
| `meshes/actors/quadrupeda/animations` | `jumptraversal` |
| `meshes/actors/quadrupedb/animations` | `jumptraversal` |
| `meshes/actors/quadrupedc/animations` | `jumptraversal` |
| `meshes/actors/terrormorph/animations` | `jumptraversal`, `traversal_door` |

## Footfall labels against foot contact

Each base-set gait is posed over its humanoid skeleton at 60 samples a second. By the
**low** rule a leg is down when its ankle or toe bone is in the bottom fifth of the leg's
lift range. The **low and still** rule, for clips with a displacement source, also needs
that bone to move over the ground at under 35 % of the clip's speed. A touchdown is the
start of a down span; spans under 3 samples are ignored. This is the census's own rule,
shared with no runtime code, so the offsets say how the labels sit against it and not what
the original engines did. The offset is the label's time minus that leg's nearest
touchdown: positive means the label comes after the foot is down. The last two columns count
labels with a touchdown of the foot they name within 100 ms, and labels with only the other
foot's that close.

| Game | Rule | Gaits | Footfall labels | Foot down at the label | With a touchdown | Median offset, ms | Median size, ms | 90th percentile size, ms | Named foot lands | Only the other lands |
|---|---|---|---|---|---|---|---|---|---|---|
| Oblivion | low | 6 | 12 | 10 | 12 | 150 | 150 | 283 | 5 | 2 |
| Oblivion | low and still | 6 | 12 | 9 | 12 | 50 | 50 | 100 | 10 | 0 |
| Fallout 3 | low | 5 | 10 | 10 | 9 | 50 | 50 | 83 | 8 | 0 |
| Fallout 3 | low and still | 5 | 10 | 10 | 10 | 50 | 50 | 67 | 10 | 0 |
| Fallout New Vegas | low | 7 | 14 | 8 | 14 | -100 | 167 | 467 | 7 | 2 |
| Fallout New Vegas | low and still | 7 | 14 | 4 | 14 | 0 | 283 | 550 | 4 | 5 |
| Skyrim LE | low | 17 | 34 | 34 | 34 | 50 | 50 | 83 | 32 | 0 |
| Skyrim SE | low | 17 | 34 | 34 | 34 | 50 | 50 | 83 | 32 | 0 |
| Fallout 4 | low | 4 | 8 | 8 | 8 | 150 | 150 | 350 | 0 | 0 |
| Fallout 4 | low and still | 4 | 8 | 8 | 8 | 67 | 67 | 83 | 8 | 0 |

**Gaits whose labels fit the other foot better.** Gaits where more labels find only the
other foot landing than the foot they name, by the stricter rule the clip allows.

| Game | Gaits |
|---|---|
| Oblivion | none |
| Fallout 3 | none |
| Fallout New Vegas | `mtfastleft`, `mtforward`, `mtleft`, `mtright` |
| Skyrim LE | none |
| Skyrim SE | none |
| Fallout 4 | none |

**Pose check.** A gait that travels must keep some foot low and still for a quarter of its
length; one that fails is posed wrongly or carries a speed its feet do not match, and its
labels are left out above. Clips with no displacement source cannot be checked.

| Game | Gaits checked | Failed |
|---|---|---|
| Oblivion | 8 | `walkfastleft`, `walkfastright` |
| Fallout 3 | 8 | `mtfastforward`, `mtfastleft`, `mtfastright` |
| Fallout New Vegas | 8 | `mtfastright` |
| Skyrim LE | 0 | none |
| Skyrim SE | 0 | none |
| Fallout 4 | 4 | none |

## The Skyrim horse's labels against its hooves

For each label on the horse's clips that carry `FootFront` or `FootBack`: which hoof has the
touchdown closest to it, when one is within 100 ms, by the low rule. Two hooves that land
together are counted for whichever is a sample closer.

| Game | Clips | Label | Labels | front left | front right | rear left | rear right | no hoof |
|---|---|---|---|---|---|---|---|---|
| Skyrim LE | 24 | `FootBack` | 63 | 8 | 8 | 24 | 20 | 3 |
| Skyrim LE | 24 | `FootFront` | 47 | 19 | 16 | 4 | 5 | 3 |
| Skyrim LE | 24 | `SyncLeft` | 8 | 6 | 0 | 0 | 2 | 0 |
| Skyrim LE | 24 | `SyncRight` | 8 | 0 | 3 | 5 | 0 | 0 |
| Skyrim SE | 24 | `FootBack` | 63 | 8 | 8 | 24 | 20 | 3 |
| Skyrim SE | 24 | `FootFront` | 47 | 19 | 16 | 4 | 5 | 3 |
| Skyrim SE | 24 | `SyncLeft` | 8 | 6 | 0 | 0 | 2 | 0 |
| Skyrim SE | 24 | `SyncRight` | 8 | 0 | 3 | 5 | 0 | 0 |

## Feet at ground height in airborne and crouch clips

How many of the two feet are at ground height (an ankle or toe within 3 units of its
bind-pose height) through a clip's first 3 samples, its last 3, and the whole clip. Height
is relative to the skeleton's origin, so a falling pose whose straight legs sit at standing
height also counts; the clip's name says whether that is a contact.

| Game | Clip | Kind | At the start | At the end | Throughout |
|---|---|---|---|---|---|
| Oblivion | `jumpland` | airborne | 0 | 2 | 0 |
| Oblivion | `jumploop` | airborne | 0 | 0 | 0 |
| Oblivion | `jumpstart` | airborne | 1 | 0 | 0 |
| Oblivion | `sneakbowidle` | crouch | 2 | 2 | 2 |
| Oblivion | `sneakhandtohandidle` | crouch | 2 | 2 | 2 |
| Oblivion | `sneakidle` | crouch | 2 | 2 | 2 |
| Oblivion | `sneakonehandidle` | crouch | 2 | 2 | 2 |
| Oblivion | `sneakstaffblockidle` | crouch | 2 | 2 | 2 |
| Oblivion | `sneakstaffidle` | crouch | 2 | 2 | 2 |
| Oblivion | `sneaktwohandidle` | crouch | 2 | 2 | 2 |
| Fallout 3 | `mtjumpland` | airborne | 1 | 2 | 1 |
| Fallout 3 | `mtjumplandbackward` | airborne | 2 | 1 | 1 |
| Fallout 3 | `mtjumplandforward` | airborne | 1 | 1 | 0 |
| Fallout 3 | `mtjumplandleft` | airborne | 1 | 1 | 0 |
| Fallout 3 | `mtjumplandright` | airborne | 0 | 1 | 0 |
| Fallout 3 | `mtjumploop` | airborne | 2 | 0 | 0 |
| Fallout 3 | `mtjumploopbackward` | airborne | 1 | 2 | 0 |
| Fallout 3 | `mtjumploopforward` | airborne | 1 | 1 | 0 |
| Fallout 3 | `mtjumploopleft` | airborne | 1 | 1 | 0 |
| Fallout 3 | `mtjumploopright` | airborne | 1 | 0 | 0 |
| Fallout 3 | `sneak1hmblockidle` | crouch | 2 | 2 | 2 |
| Fallout 3 | `sneak1hmidle` | crouch | 2 | 2 | 2 |
| Fallout 3 | `sneak2hmblockidle` | crouch | 2 | 2 | 2 |
| Fallout 3 | `sneakmtidle` | crouch | 2 | 2 | 2 |
| Fallout New Vegas | `mtjumpland` | airborne | 1 | 2 | 1 |
| Fallout New Vegas | `mtjumplandbackward` | airborne | 2 | 1 | 1 |
| Fallout New Vegas | `mtjumplandforward` | airborne | 1 | 0 | 0 |
| Fallout New Vegas | `mtjumplandleft` | airborne | 1 | 1 | 0 |
| Fallout New Vegas | `mtjumplandright` | airborne | 1 | 1 | 0 |
| Fallout New Vegas | `mtjumploop` | airborne | 2 | 0 | 0 |
| Fallout New Vegas | `mtjumploopbackward` | airborne | 1 | 2 | 0 |
| Fallout New Vegas | `mtjumploopforward` | airborne | 1 | 0 | 0 |
| Fallout New Vegas | `mtjumploopleft` | airborne | 1 | 1 | 0 |
| Fallout New Vegas | `mtjumploopright` | airborne | 1 | 1 | 0 |
| Fallout New Vegas | `sneak1hmblockidle` | crouch | 2 | 2 | 2 |
| Fallout New Vegas | `sneak1hmidle` | crouch | 2 | 2 | 2 |
| Fallout New Vegas | `sneak2hmblockidle` | crouch | 2 | 2 | 2 |
| Fallout New Vegas | `sneakmtidle` | crouch | 2 | 2 | 2 |
| Skyrim LE | `mt_jump` | airborne | 2 | 2 | 0 |
| Skyrim LE | `mt_jumpfall` | airborne | 1 | 1 | 1 |
| Skyrim LE | `mt_jumpfallleft` | airborne | 1 | 1 | 1 |
| Skyrim LE | `mt_jumpfallright` | airborne | 1 | 1 | 1 |
| Skyrim LE | `mt_jumpfast` | airborne | 2 | 2 | 0 |
| Skyrim LE | `mt_jumpfastleft` | airborne | 0 | 2 | 0 |
| Skyrim LE | `mt_jumpfastright` | airborne | 0 | 2 | 0 |
| Skyrim LE | `mt_jumpland` | airborne | 2 | 2 | 2 |
| Skyrim LE | `mt_jumplandleft` | airborne | 1 | 2 | 1 |
| Skyrim LE | `mt_jumplandright` | airborne | 1 | 2 | 1 |
| Skyrim LE | `mt_jumpleft` | airborne | 2 | 2 | 0 |
| Skyrim LE | `mt_jumpright` | airborne | 2 | 2 | 0 |
| Skyrim LE | `cannibal_feedcrouching` | crouch | 2 | 2 | 1 |
| Skyrim LE | `idlepraycrouched_enter` | crouch | 2 | 2 | 2 |
| Skyrim LE | `idlepraycrouched_exit` | crouch | 2 | 2 | 2 |
| Skyrim LE | `idlepraycrouched_loop` | crouch | 2 | 2 | 2 |
| Skyrim LE | `idlewarmhands_crouched` | crouch | 2 | 2 | 2 |
| Skyrim LE | `idlewarmhands_crouched_d1` | crouch | 2 | 2 | 2 |
| Skyrim LE | `idlewarmhands_crouched_d2` | crouch | 2 | 2 | 2 |
| Skyrim LE | `idlewarmhands_crouched_d3` | crouch | 2 | 2 | 2 |
| Skyrim LE | `idlewarmhands_crouched_d4` | crouch | 2 | 2 | 2 |
| Skyrim LE | `idlewarmhands_crouched_enter` | crouch | 2 | 2 | 2 |
| Skyrim LE | `idlewarmhands_crouched_exit` | crouch | 2 | 2 | 2 |
| Skyrim LE | `idlewarmhands_crouched_pot` | crouch | 2 | 2 | 2 |
| Skyrim LE | `idlewarmhands_crouched_pot_d1` | crouch | 2 | 2 | 2 |
| Skyrim LE | `sneak1hm_idle` | crouch | 2 | 2 | 2 |
| Skyrim LE | `sneakbow_idledrawn` | crouch | 2 | 2 | 2 |
| Skyrim LE | `sneakh2h_idle` | crouch | 2 | 2 | 2 |
| Skyrim LE | `sneakmtidle` | crouch | 2 | 2 | 2 |
| Skyrim SE | `mt_jump` | airborne | 2 | 2 | 0 |
| Skyrim SE | `mt_jumpfall` | airborne | 1 | 1 | 1 |
| Skyrim SE | `mt_jumpfallleft` | airborne | 1 | 1 | 1 |
| Skyrim SE | `mt_jumpfallright` | airborne | 1 | 1 | 1 |
| Skyrim SE | `mt_jumpfast` | airborne | 2 | 2 | 0 |
| Skyrim SE | `mt_jumpfastleft` | airborne | 0 | 2 | 0 |
| Skyrim SE | `mt_jumpfastright` | airborne | 0 | 2 | 0 |
| Skyrim SE | `mt_jumpland` | airborne | 2 | 2 | 2 |
| Skyrim SE | `mt_jumplandleft` | airborne | 1 | 2 | 1 |
| Skyrim SE | `mt_jumplandright` | airborne | 1 | 2 | 1 |
| Skyrim SE | `mt_jumpleft` | airborne | 2 | 2 | 0 |
| Skyrim SE | `mt_jumpright` | airborne | 2 | 2 | 0 |
| Skyrim SE | `cannibal_feedcrouching` | crouch | 2 | 2 | 1 |
| Skyrim SE | `idlepraycrouched_enter` | crouch | 2 | 2 | 2 |
| Skyrim SE | `idlepraycrouched_exit` | crouch | 2 | 2 | 2 |
| Skyrim SE | `idlepraycrouched_loop` | crouch | 2 | 2 | 2 |
| Skyrim SE | `idlewarmhands_crouched` | crouch | 2 | 2 | 2 |
| Skyrim SE | `idlewarmhands_crouched_d1` | crouch | 2 | 2 | 2 |
| Skyrim SE | `idlewarmhands_crouched_d2` | crouch | 2 | 2 | 2 |
| Skyrim SE | `idlewarmhands_crouched_d3` | crouch | 2 | 2 | 2 |
| Skyrim SE | `idlewarmhands_crouched_d4` | crouch | 2 | 2 | 2 |
| Skyrim SE | `idlewarmhands_crouched_enter` | crouch | 2 | 2 | 2 |
| Skyrim SE | `idlewarmhands_crouched_exit` | crouch | 2 | 2 | 2 |
| Skyrim SE | `idlewarmhands_crouched_pot` | crouch | 2 | 2 | 2 |
| Skyrim SE | `idlewarmhands_crouched_pot_d1` | crouch | 2 | 2 | 2 |
| Skyrim SE | `sneak1hm_idle` | crouch | 2 | 2 | 2 |
| Skyrim SE | `sneakbow_idledrawn` | crouch | 2 | 2 | 2 |
| Skyrim SE | `sneakh2h_idle` | crouch | 2 | 2 | 2 |
| Skyrim SE | `sneakmtidle` | crouch | 2 | 2 | 2 |
| Fallout 4 | `jumpimpactland` | airborne | 2 | 2 | 2 |
| Fallout 4 | `jumpinplace` | airborne | 2 | 0 | 0 |
| Fallout 4 | `jumpinplacefall` | airborne | 0 | 0 | 0 |
| Fallout 4 | `jumpinplaceland` | airborne | 0 | 2 | 0 |
| Fallout 4 | `jumprun` | airborne | 1 | 0 | 0 |
| Fallout 4 | `jumprunfall` | airborne | 0 | 0 | 0 |
| Fallout 4 | `jumprunimpactland` | airborne | 1 | 0 | 0 |
| Fallout 4 | `jumprunland` | airborne | 1 | 1 | 0 |
| Fallout 4 | `jumpwalk` | airborne | 1 | 0 | 0 |
| Fallout 4 | `jumpwalkfall` | airborne | 0 | 2 | 0 |
| Fallout 4 | `jumpwalkland` | airborne | 1 | 2 | 0 |
| Fallout 4 | `idletosneaktrans` | crouch | 2 | 2 | 2 |
| Fallout 4 | `sneakidle` | crouch | 2 | 2 | 2 |
| Fallout 4 | `sneaktoidletrans` | crouch | 2 | 2 | 2 |

## Creature leg chains

**Candidates, not authored data.** For each creature skeleton, a foot is a bone named for a
foot, toe, hoof, paw, finger or claw that sits in the bottom 15 % of the bind pose; its leg
runs up until the next bone also carries another leg. Each chain is written as its top and
lowest bone, with the number of bones. An odd or zero count needs a look by hand: the rule
may have missed a leg, or the creature may have none.

| Game | Skeletons | 2 legs | 4 legs | 6 legs | 8 legs | Other even | Odd | None found | Not read |
|---|---|---|---|---|---|---|---|---|---|
| Oblivion | 43 | 26 | 7 | 0 | 0 | 2 | 2 | 6 | 0 |
| Fallout 3 | 25 | 8 | 3 | 2 | 2 | 1 | 1 | 8 | 0 |
| Fallout New Vegas | 39 | 8 | 5 | 2 | 2 | 3 | 1 | 18 | 0 |
| Skyrim LE | 34 | 14 | 6 | 0 | 3 | 1 | 2 | 8 | 0 |
| Skyrim SE | 44 | 19 | 6 | 1 | 3 | 1 | 2 | 12 | 0 |
| Fallout 4 | 39 | 12 | 6 | 0 | 3 | 1 | 0 | 17 | 0 |

### Oblivion leg chains

| Skeleton | Legs | Chains |
|---|---|---|
| `baliwog` | 10 | `Bip01 L Finger0` → `Bip01 L Finger0` (1); `Bip01 L Finger1` → `Bip01 L Finger1` (1); `Bip01 L Finger2` → `Bip01 L Finger2` (1); `Bip01 L Finger3` → `Bip01 L Finger3` (1); `Bip01 R Finger0` → `Bip01 R Finger0` (1); `Bip01 R Finger1` → `Bip01 R Finger1` (1); `Bip01 R Finger2` → `Bip01 R Finger2` (1); `Bip01 R Finger3` → `Bip01 R Finger3` (1); `Bip01 L Thigh` → `Bip01 L Toe2` (4); `Bip01 R Thigh` → `Bip01 R Toe2` (4) |
| `bear` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `boar` | 4 | `Bip01 L Clavicle` → `Bip01 L Finger01` (6); `Bip01 R Clavicle` → `Bip01 R Finger01` (6); `Bip01 L Thigh` → `Bip01 L Toe01` (5); `Bip01 R Thigh` → `Bip01 R Toe01` (5) |
| `boxtest` | 0 | - |
| `clannfear` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `daedroth` | 2 | `Bip01 L Thigh` → `Bip01 L Toe11` (5); `Bip01 R Thigh` → `Bip01 R Toe11` (5) |
| `deer` | 4 | `Bip01 L Clavicle` → `Bip02 L Finger0Nub` (7); `Bip01 R Clavicle` → `Bip02 R Finger0Nub` (7); `Bip01 L Thigh` → `Bip02 L Toe0Nub` (6); `Bip01 R Thigh` → `Bip02 R Toe0Nub` (6) |
| `dog` | 4 | `Bip01 L Clavicle` → `Bip01 L Finger0` (5); `Bip01 R Clavicle` → `Bip01 R Finger0` (5); `Bip01 L Thigh` → `Bip01 L Toe01` (5); `Bip01 R Thigh` → `Bip01 R Toe01` (5) |
| `elytra` | 0 | - |
| `flameatronach` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `fleshatronach` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `frostatronach` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `gatekeeper` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `ghost` | 0 | - |
| `gnarl` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `goblin` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `grummite` | 2 | `Bip01 L Thigh` → `Bip01 L Toe32` (6); `Bip01 R Thigh` → `Bip01 R Toe32` (6) |
| `horse` | 4 | `Bip02 L Clavicle` → `Bip02 L Finger01` (6); `Bip02 R Clavicle` → `Bip02 R Finger01` (6); `Bip02 L Thigh` → `Bip02 L Toe01` (5); `Bip02 R Thigh` → `Bip02 R Toe01` (5) |
| `hunger` | 0 | - |
| `imp` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `jyggylag` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `landdreugh` | 4 | `Bip01 RThigh2` → `Bip01 RFoot6Nub` (6); `Bip01 LThigh2` → `Bip01 LFoot6Nub` (6); `Bip01 RThigh1` → `Bip01 RFoot3Nub` (6); `Bip01 LThigh1` → `Bip01 LFoot3Nub` (6) |
| `lich` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `mehrunesdagon` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `minotaur` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (5); `Bip01 R Thigh` → `Bip01 R Toe0` (5) |
| `mountainlion` | 4 | `Bip01 L Clavicle` → `Bip01 L Finger0` (5); `Bip01 R Clavicle` → `Bip01 R Finger0` (5); `Bip01 L Thigh` → `Bip01 L Toe01` (5); `Bip01 R Thigh` → `Bip01 R Toe01` (5) |
| `mudcrab` | 3 | `Bip01 Pelvis L2` → `Bip01 Toe L2` (5); `Bip01 Pelvis L3` → `Bip01 Toe L3` (5); `Bip01 Pelvis R2` → `Bip01 Toe R2` (5) |
| `murkdweller` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `ogre` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `rat` | 12 | `Bip01 L Finger0` → `Bip01 L Finger0` (1); `Bip01 L Finger1` → `Bip01 L Finger11` (2); `Bip01 L Finger2` → `Bip01 L Finger2` (1); `Bip01 L Finger3` → `Bip01 L Finger3` (1); `Bip01 L Finger4` → `Bip01 L Finger41` (2); `Bip01 R Finger0` → `Bip01 R Finger0` (1); `Bip01 R Finger1` → `Bip01 R Finger11` (2); `Bip01 R Finger2` → `Bip01 R Finger2` (1); `Bip01 R Finger3` → `Bip01 R Finger3` (1); `Bip01 R Finger4` → `Bip01 R Finger41` (2); `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `scamp` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `shambles` | 2 | `Bip01 L Thigh` → `Bip01 L Toe2` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `sheep` | 4 | `Bip01 L Clavicle` → `Bip01 L Finger0` (5); `Bip01 R Clavicle` → `Bip01 R Finger0` (5); `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `skeleton` | 2 | `Bip01 L Thigh` → `Bip01 L Toe1` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `slaughterfish` | 2 | `Bip01 L Thigh` → `Bip01 L Foot` (3); `Bip01 R Thigh` → `Bip01 R Foot` (3) |
| `spiderdaedra` | 1 | `Scene Root` → `Bip01 R Toe05` (10) |
| `spriggan` | 2 | `Bip01 L Thigh` → `Bip01 L Toe2` (4); `Bip01 R Thigh` → `Bip01 R Toe2` (4) |
| `stormatronach` | 2 | `Bip01 L Thigh` → `Rock LToe0` (5); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `troll` | 2 | `Bip01 L Thigh` → `Bip01 L Toe12` (6); `Bip01 R Thigh` → `Bip01 R Toe12` (6) |
| `willothewisp` | 0 | - |
| `wraith` | 0 | - |
| `xivilai` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `zombie` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |

### Fallout 3 leg chains

| Skeleton | Legs | Chains |
|---|---|---|
| `blowfly` | 0 | - |
| `brahmin` | 4 | `Bip01 L Clavicle` → `Bip01 L Finger0` (5); `Bip01 R Clavicle` → `Bip01 R Finger0` (5); `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `centaur` | 8 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4); `Bip01 L Finger0` → `Bip01 L Finger0` (1); `Bip01 L Finger1` → `Bip01 L Finger1` (1); `Bip01 R Finger0` → `Bip01 R Finger0` (1); `Bip01 R Finger1` → `Bip01 R Finger1` (1); `Bip01 L2 Thigh` → `Bip01 L2 Foot` (3); `Bip01 R2 Thigh` → `Bip01 R2 Foot` (3) |
| `deathclaw` | 2 | `Bip01 L Thigh` → `Bip01 L Toe2` (4); `Bip01 R Thigh` → `Bip01 R Toe2` (4) |
| `dog` | 4 | `Bip01 L Clavicle` → `Bip01 L Finger0` (5); `Bip01 R Clavicle` → `Bip01 R Finger0` (5); `Bip01 L Thigh` → `Bip01 L Toe01` (5); `Bip01 R Thigh` → `Bip01 R Toe01` (5) |
| `eyebot` | 0 | - |
| `ghoul` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `giantant` | 0 | - |
| `libertyprime` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe01` (5) |
| `minisentryturret` | 0 | - |
| `mirelurk` | 3 | `RightClawLower` → `RightClawLower` (1); `Bip01 L Thigh` → `Bip01 L Toe1` (4); `Bip01 R Thigh` → `Bip01 R Toe1` (4) |
| `mirelurkking` | 2 | `Bip01 L Thigh` → `Bip01 L Toe1` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `mistergutsy` | 0 | - |
| `molerat` | 10 | `Bip01 L Finger0` → `Bip01 L Finger01` (2); `Bip01 L Finger1` → `Bip01 L Finger11` (2); `Bip01 L Finger2` → `Bip01 L Finger21` (2); `Bip01 L Finger3` → `Bip01 L Finger31` (2); `Bip01 R Finger0` → `Bip01 R Finger01` (2); `Bip01 R Finger1` → `Bip01 R Finger11` (2); `Bip01 R Finger2` → `Bip01 R Finger21` (2); `Bip01 R Finger3` → `Bip01 R Finger31` (2); `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `protectron` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `queenant` | 6 | `Bip01 L Thigh Front` → `Bip01 L Toe Front` (4); `Bip01 R Thigh Front` → `Bip01 R Toe Front` (4); `Bip01 L Thigh Mid` → `Bip01 L Toe Mid` (4); `Bip01 R Thigh Mid` → `Bip01 R Toe Mid` (4); `Bip01 R Thigh Rear` → `Bip01 R Toe Rear` (4); `Bip01 L Thigh Rear` → `Bip01 L Toe Rear` (4) |
| `radroach` | 4 | `Bip01 R Thigh11` → `Bip01 R Foot11` (3); `Bip01 L Thigh11` → `Bip01 L Foot11` (3); `Bip01 L Thigh01` → `Bip01 L Foot01` (3); `Bip01 R Thigh01` → `Bip01 R Foot01` (3) |
| `radscorpion` | 8 | `Bip01 R Thigh_4` → `Bip01 R FootNub_4` (5); `Bip01 R Thigh_3` → `Bip01 R FootNub_3` (5); `Bip01 R Thigh_2` → `Bip01 R FootNub_2` (5); `Bip01 L Thigh_1` → `Bip01 L FootNub_1` (5); `Bip01 L Thigh_2` → `Bip01 L FootNub_2` (5); `Bip01 L Thigh_3` → `Bip01 L FootNub_3` (5); `Bip01 L Thigh_4` → `Bip01 L FootNub_4` (5); `Bip01 R Thigh_1` → `Bip01 R FootNub_1` (5) |
| `robobrain` | 6 | `Bip01 L Finger0` → `Bip01 L Finger0` (1); `Bip01 L Finger1` → `Bip01 L Finger1` (1); `Bip01 R Finger1` → `Bip01 R Finger1` (1); `Bip01 R Finger0` → `Bip01 R Finger0` (1); `Bip01 R Thigh` → `Bip01 R Foot` (2); `Bip01 L Thigh` → `Bip01 L Foot` (2) |
| `sentrybot` | 0 | - |
| `sentryturret` | 0 | - |
| `smbehemoth` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `smspinebreaker` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `yaoguai` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `zaxeye` | 0 | - |

### Fallout New Vegas leg chains

| Skeleton | Legs | Chains |
|---|---|---|
| `blowfly` | 0 | - |
| `brahmin` | 4 | `Bip01 L Clavicle` → `Bip01 L Finger0` (5); `Bip01 R Clavicle` → `Bip01 R Finger0` (5); `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `centaur` | 8 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4); `Bip01 L Finger0` → `Bip01 L Finger0` (1); `Bip01 L Finger1` → `Bip01 L Finger1` (1); `Bip01 R Finger0` → `Bip01 R Finger0` (1); `Bip01 R Finger1` → `Bip01 R Finger1` (1); `Bip01 L2 Thigh` → `Bip01 L2 Foot` (3); `Bip01 R2 Thigh` → `Bip01 R2 Foot` (3) |
| `deathclaw` | 2 | `Bip01 L Thigh` → `Bip01 L Toe2` (4); `Bip01 R Thigh` → `Bip01 R Toe2` (4) |
| `dog` | 4 | `Bip01 L Clavicle` → `Bip01 L Finger0` (5); `Bip01 R Clavicle` → `Bip01 R Finger0` (5); `Bip01 L Thigh` → `Bip01 L Toe01` (5); `Bip01 R Thigh` → `Bip01 R Toe01` (5) |
| `eyebot` | 0 | - |
| `ghoul` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `giantant` | 0 | - |
| `libertyprime` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe01` (5) |
| `minisentryturret` | 0 | - |
| `mirelurk` | 3 | `RightClawLower` → `RightClawLower` (1); `Bip01 L Thigh` → `Bip01 L Toe1` (4); `Bip01 R Thigh` → `Bip01 R Toe1` (4) |
| `mirelurkking` | 2 | `Bip01 L Thigh` → `Bip01 L Toe1` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `mistergutsy` | 0 | - |
| `molerat` | 10 | `Bip01 L Finger0` → `Bip01 L Finger01` (2); `Bip01 L Finger1` → `Bip01 L Finger11` (2); `Bip01 L Finger2` → `Bip01 L Finger21` (2); `Bip01 L Finger3` → `Bip01 L Finger31` (2); `Bip01 R Finger0` → `Bip01 R Finger01` (2); `Bip01 R Finger1` → `Bip01 R Finger11` (2); `Bip01 R Finger2` → `Bip01 R Finger21` (2); `Bip01 R Finger3` → `Bip01 R Finger31` (2); `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `nightstalker` | 4 | `Bip01LCalf` → `Bip01LRearFinger2` (5); `Bip01RCalf` → `Bip01 RRearFinger2` (5); `Bip01RClavicle` → `Bip01RFrontFinger2` (6); `Bip01LClavicle` → `Bip01LFrontFinger2` (6) |
| `nvbighorner` | 4 | `Bip01 L Clavicle` → `Bip01 L Finger0` (5); `Bip01 R Clavicle` → `Bip01 R Finger0` (5); `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `nvcazadores` | 0 | - |
| `nvfestus` | 0 | - |
| `nvgecko` | 2 | `Bip01 L Thigh` → `Bip01 L Toe12` (5); `Bip01 R Thigh` → `Bip01 R Toe12` (5) |
| `nvgiantrat` | 10 | `Bip01 L Finger0` → `Bip01 L Finger0` (1); `Bip01 L Finger1` → `Bip01 L Finger1` (1); `Bip01 L Finger2` → `Bip01 L Finger2` (1); `Bip01 L Finger3` → `Bip01 L Finger3` (1); `Bip01 R Finger0` → `Bip01 R Finger0` (1); `Bip01 R Finger1` → `Bip01 R Finger1` (1); `Bip01 R Finger2` → `Bip01 R Finger2` (1); `Bip01 R Finger3` → `Bip01 R Finger3` (1); `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `nvmantis` | 0 | - |
| `nvmrhouse` | 0 | - |
| `nvpenthouemaincomputer` | 0 | - |
| `nvraven` | 0 | - |
| `nvsecuritron` | 0 | - |
| `nvsporecarrier` | 10 | `Bip01 L Finger0` → `Bip01 L Finger02` (3); `Bip01 L Finger1` → `Bip01 L Finger12` (3); `Bip01 L Finger2` → `Bip01 L Finger22` (3); `Bip01 L Finger3` → `Bip01 L Finger32` (3); `Bip01 R Finger0` → `Bip01 R Finger02` (3); `Bip01 R Finger1` → `Bip01 R Finger12` (3); `Bip01 R Finger2` → `Bip01 R Finger22` (3); `Bip01 R Finger3` → `Bip01 R Finger32` (3); `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `nvsporeplant` | 0 | - |
| `nvtumbleweed` | 0 | - |
| `nvvoid` | 0 | - |
| `protectron` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `queenant` | 6 | `Bip01 L Thigh Front` → `Bip01 L Toe Front` (4); `Bip01 R Thigh Front` → `Bip01 R Toe Front` (4); `Bip01 L Thigh Mid` → `Bip01 L Toe Mid` (4); `Bip01 R Thigh Mid` → `Bip01 R Toe Mid` (4); `Bip01 R Thigh Rear` → `Bip01 R Toe Rear` (4); `Bip01 L Thigh Rear` → `Bip01 L Toe Rear` (4) |
| `radroach` | 4 | `Bip01 R Thigh11` → `Bip01 R Foot11` (3); `Bip01 L Thigh11` → `Bip01 L Foot11` (3); `Bip01 L Thigh01` → `Bip01 L Foot01` (3); `Bip01 R Thigh01` → `Bip01 R Foot01` (3) |
| `radscorpion` | 8 | `Bip01 R Thigh_4` → `Bip01 R FootNub_4` (5); `Bip01 R Thigh_3` → `Bip01 R FootNub_3` (5); `Bip01 R Thigh_2` → `Bip01 R FootNub_2` (5); `Bip01 L Thigh_1` → `Bip01 L FootNub_1` (5); `Bip01 L Thigh_2` → `Bip01 L FootNub_2` (5); `Bip01 L Thigh_3` → `Bip01 L FootNub_3` (5); `Bip01 L Thigh_4` → `Bip01 L FootNub_4` (5); `Bip01 R Thigh_1` → `Bip01 R FootNub_1` (5) |
| `robobrain` | 6 | `Bip01 L Finger0` → `Bip01 L Finger0` (1); `Bip01 L Finger1` → `Bip01 L Finger1` (1); `Bip01 R Finger1` → `Bip01 R Finger1` (1); `Bip01 R Finger0` → `Bip01 R Finger0` (1); `Bip01 R Thigh` → `Bip01 R Foot` (2); `Bip01 L Thigh` → `Bip01 L Foot` (2) |
| `sentrybot` | 0 | - |
| `sentryturret` | 0 | - |
| `smbehemoth` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `smspinebreaker` | 2 | `Bip01 L Thigh` → `Bip01 L Toe0` (4); `Bip01 R Thigh` → `Bip01 R Toe0` (4) |
| `zaxeye` | 0 | - |

### Skyrim LE leg chains

| Skeleton | Legs | Chains |
|---|---|---|
| `ambient/chicken` | 8 | `LAnkleToe00` → `LAnkleToe00` (1); `LAnkleToe10` → `LAnkleToe10` (1); `LAnkleToe20` → `LAnkleToe21` (2); `LAnkleToe30` → `LAnkleToe30` (1); `RAnkleToe00` → `RAnkleToe00` (1); `RAnkleToe10` → `RAnkleToe10` (1); `RAnkleToe20` → `RAnkleToe21` (2); `RAnkleToe30` → `RAnkleToe30` (1) |
| `ambient/hare` | 2 | `RabbitLLegThi` → `RabbitLLegToe` (4); `RabbitRLegThi` → `RabbitRLegToe` (4) |
| `atronachflame` | 2 | `FireAtronach_L Thigh [LThg]` → `FireAtronach_L Toe0 [LToe]` (4); `FireAtronach_R Thigh [RThg]` → `FireAtronach_R Toe0 [RToe]` (4) |
| `atronachfrost` | 2 | `NPC L Thigh [LThg]` → `NPC L Foot [Lft ]` (3); `NPC R Thigh [LThg]` → `NPC R Foot [Lft ]` (3) |
| `atronachstorm` | 5 | `L Foot Rock 1` → `L Foot Rock 1` (1); `L Foot Rock 2` → `L Foot Rock 2` (1); `L Foot Rock 3` → `L Foot Rock 3` (1); `R Foot Rock 1` → `R Foot Rock 1` (1); `R Foot Rock 2` → `R Foot Rock 2` (1) |
| `bear` | 2 | `NPC LLeg1` → `NPC L_Toe` (5); `NPC RLeg1` → `NPC R_Toe` (5) |
| `canine` | 4 | `Canine_LFrontLegShoulderblade` → `Canine_LFrontLegToe` (5); `Canine_RFrontLegShoulderblade` → `Canine_RFrontLegToe` (5); `Canine_LBackLeg1` → `Canine_LBackLegToe` (4); `Canine_RBackLeg1` → `Canine_RBackLegToe` (4) |
| `chaurus` | 0 | - |
| `cow` | 4 | `R_Scapula` → `R_FrontHoof` (6); `L_Scapula` → `L_FrontHoof` (6); `RFemur` → `RRearHoof` (5); `LFemur` → `LRearHoof` (5) |
| `deer` | 4 | `ElkLFemur` → `ElkLRearHoof` (5); `ElkRFemur` → `ElkRRearHoof` (5); `ElkLScapula` → `ElkLFrontHoof` (6); `ElkRScapula` → `ElkRFrontHoof` (6) |
| `dragon` | 2 | `NPC LLegThigh` → `NPC LLegToe4` (5); `NPC RLegThigh` → `NPC RLegToe2` (5) |
| `dragonpriest` | 2 | `DragPriestNPC L Thigh [LThg]` → `DragPriestNPC L Toe[LToe]` (4); `DragPriestNPC R Thigh [RThg]` → `DragPriestNPC R Toe0 [RToe]` (4) |
| `draugr` | 2 | `NPC L Thigh [LThg]` → `NPC L Toe0 [LToe]` (4); `NPC R Thigh [RThg]` → `NPC R Toe0 [RToe]` (4) |
| `dwarvenspherecenturion` | 0 | - |
| `dwarvenspider` | 0 | - |
| `dwarvensteamcenturion` | 2 | `NPC L Thigh [LThg]` → `NPC L Toe0 [LToe]` (4); `NPC R Thigh [RThg]` → `NPC R Toe0 [RToe]` (4) |
| `falmer` | 2 | `NPC L Thigh` → `NPC L Toe0` (4); `NPC R Thigh` → `NPC R Toe0` (4) |
| `frostbitespider` | 8 | `Leg_L[00]` → `[LToe0]` (6); `Leg_R[00]` → `[RToe0]` (6); `Leg_L[10]` → `[LToe1]` (6); `Leg_R[10]` → `[RToe1]` (6); `Leg_L[20]` → `[LToe2]` (6); `Leg_R[20]` → `[RToe2]` (6); `Leg_L[30]` → `[LToe3]` (6); `Leg_R[30]` → `[RToe3]` (6) |
| `giant` | 2 | `NPC L Thigh [RThg]` → `NPC L Toe0 [RToe]` (4); `NPC R Thigh [RThg]` → `NPC R Toe0 [RToe]` (4) |
| `goat` | 4 | `Goat_LFrontLegShoulderblade` → `Goat_LFrontLegToe` (6); `Goat_RFrontLegShoulderblade` → `Goat_RFrontLegToe` (6); `Goat_LBackLeg_Thigh` → `Goat_LBackLegToe` (4); `Goat_RBackLeg_Thigh` → `Goat_RBackLegToe` (4) |
| `hagraven` | 2 | `NPC L Thigh [LThg]` → `NPC L Toe0 [LToe]` (4); `NPC R Thigh [LThg]` → `NPC R Toe0 [LToe]` (4) |
| `horker` | 4 | `Horker_LFrontLegShoulderblade` → `Horker_LFrontLegToe` (5); `Horker_RFrontLegShoulderblade` → `Horker_RFrontLegToe` (5); `Horker_RBackLeg_Thigh` → `Horker_RBackLegToe` (4); `Horker_LBackLeg_Thigh` → `Horker_LBackLegToe` (4) |
| `horse` | 4 | `HorseFrontRLegScapula` → `HorseFrontRLegFrontHoof` (6); `HorseLScapula` → `HorseLFrontHoof` (6); `HorseLFemur` → `HorseLRearHoof` (5); `HorseRFemur` → `HorseRRearHoof` (5) |
| `icewraith` | 0 | - |
| `mammoth` | 3 | `Mammoth Back R Upperleg` → `Mammoth Back R Foot` (3); `Mammoth Back L Upperleg` → `Mammoth Back L Foot` (3); `Mammoth Spine 1` → `Mammoth Trunk Finger` (15) |
| `mudcrab` | 0 | - |
| `sabrecat` | 10 | `Sabrecat_LeftThigh[LThi]` → `Sabrecat_LeftToe0[LT01]` (5); `Sabrecat_RightThigh[RThi]` → `Sabrecat_RightToe0[RT01]` (5); `Sabrecat_LeftFinger0[LF00]` → `Sabrecat_LeftFinger0[LF01]` (2); `Sabrecat_LeftFinger1[LF10]` → `Sabrecat_LeftFinger1[LF11]` (2); `Sabrecat_LeftFinger2[LF20]` → `Sabrecat_LeftFinger2[LF21]` (2); `Sabrecat_LeftFinger3[RF30]` → `Sabrecat_LeftFinger3[RF31]` (2); `Sabrecat_RightFinger0[RF00]` → `Sabrecat_RightFinger0[RF01]` (2); `Sabrecat_RightFinger1[RF10]` → `Sabrecat_RightFinger1[RF11]` (2); `Sabrecat_RightFinger2[RF20]` → `Sabrecat_RightFinger2[RF21]` (2); `Sabrecat_RightFinger3[RF30]` → `Sabrecat_RightFinger3[RF31]` (2) |
| `skeever` | 8 | `LLeg_Toe1` → `LLeg_Toe1` (1); `RLeg_Toe1` → `RLeg_Toe1` (1); `LLeg_Toe2` → `LLeg_Toe2` (1); `RLeg_Toe2` → `RLeg_Toe2` (1); `RLeg_Toe3` → `RLeg_Toe3` (1); `LLeg_Toe3` → `LLeg_Toe3` (1); `LLeg_Toe4` → `LLeg_Toe4` (1); `RLeg_Toe4` → `RLeg_Toe4` (1) |
| `slaughterfish` | 0 | - |
| `spriggan` | 2 | `NPC L Thigh [LThg]` → `NPC L Toe0 [LToe]` (4); `NPC R Thigh [RThg]` → `NPC R Toe0 [RToe]` (4) |
| `troll` | 2 | `NPC L Thigh [LThg]` → `NPC L Toe0 [LToe]` (4); `NPC R Thigh [RThg]` → `NPC R Toe0 [RToe]` (4) |
| `werewolfbeast` | 2 | `NPC L Thigh [LThg]` → `NPC L Toe0 [LToe]` (4); `NPC R Thigh [LThg]` → `NPC R Toe0 [LToe]` (4) |
| `wisp` | 0 | - |
| `witchlight` | 0 | - |

### Skyrim SE leg chains

| Skeleton | Legs | Chains |
|---|---|---|
| `ambient/chicken` | 8 | `LAnkleToe00` → `LAnkleToe00` (1); `LAnkleToe10` → `LAnkleToe10` (1); `LAnkleToe20` → `LAnkleToe21` (2); `LAnkleToe30` → `LAnkleToe30` (1); `RAnkleToe00` → `RAnkleToe00` (1); `RAnkleToe10` → `RAnkleToe10` (1); `RAnkleToe20` → `RAnkleToe21` (2); `RAnkleToe30` → `RAnkleToe30` (1) |
| `ambient/hare` | 2 | `RabbitLLegThi` → `RabbitLLegToe` (4); `RabbitRLegThi` → `RabbitRLegToe` (4) |
| `atronachflame` | 2 | `FireAtronach_L Thigh [LThg]` → `FireAtronach_L Toe0 [LToe]` (4); `FireAtronach_R Thigh [RThg]` → `FireAtronach_R Toe0 [RToe]` (4) |
| `atronachfrost` | 2 | `NPC L Thigh [LThg]` → `NPC L Foot [Lft ]` (3); `NPC R Thigh [LThg]` → `NPC R Foot [Lft ]` (3) |
| `atronachstorm` | 5 | `L Foot Rock 1` → `L Foot Rock 1` (1); `L Foot Rock 2` → `L Foot Rock 2` (1); `L Foot Rock 3` → `L Foot Rock 3` (1); `R Foot Rock 1` → `R Foot Rock 1` (1); `R Foot Rock 2` → `R Foot Rock 2` (1) |
| `bear` | 2 | `NPC LLeg1` → `NPC L_Toe` (5); `NPC RLeg1` → `NPC R_Toe` (5) |
| `canine` | 4 | `Canine_LFrontLegShoulderblade` → `Canine_LFrontLegToe` (5); `Canine_RFrontLegShoulderblade` → `Canine_RFrontLegToe` (5); `Canine_LBackLeg1` → `Canine_LBackLegToe` (4); `Canine_RBackLeg1` → `Canine_RBackLegToe` (4) |
| `chaurus` | 0 | - |
| `cow` | 4 | `R_Scapula` → `R_FrontHoof` (6); `L_Scapula` → `L_FrontHoof` (6); `RFemur` → `RRearHoof` (5); `LFemur` → `LRearHoof` (5) |
| `deer` | 4 | `ElkLFemur` → `ElkLRearHoof` (5); `ElkRFemur` → `ElkRRearHoof` (5); `ElkLScapula` → `ElkLFrontHoof` (6); `ElkRScapula` → `ElkRFrontHoof` (6) |
| `dlc01/chaurusflyer` | 0 | - |
| `dlc01/vampirebrute` | 2 | `NPC L Thigh [LThg]` → `NPC L Toe0 [LToe]` (4); `NPC R Thigh [RThg]` → `NPC R Toe0 [RToe]` (4) |
| `dlc02/benthiclurker` | 2 | `NPC L Thigh [RThg]` → `NPC L Toe0 [RToe]` (4); `NPC R Thigh [RThg]` → `NPC R Toe0 [RToe]` (4) |
| `dlc02/boarriekling` | 2 | `Boar_LFrontLegCollarbone` → `Boar_LFrontLegHoof_1` (5); `Boar_RFrontLeg_Collarbone` → `Boar_RFrontLeg_Hoof_1` (5) |
| `dlc02/dwarvenballistacenturion` | 0 | - |
| `dlc02/hmdaedra` | 0 | - |
| `dlc02/netch` | 0 | - |
| `dlc02/riekling` | 2 | `NPC L Thigh` → `NPC L Toe0` (4); `NPC R Thigh` → `NPC R Toe0` (4) |
| `dlc02/scrib` | 6 | `Leg3Thigh(Lbone)` → `Leg3Foot[Lft]` (4); `Leg3Thigh(Rbone)` → `Leg3Foot[Rft]` (4); `Leg2Thigh(Lbone)` → `Leg2(Ltoe1)` (6); `Leg2Thigh(Rbone)` → `Leg2(Rtoe1)` (6); `Leg1Thigh(Lbone)` → `Leg1Foot[Lft]` (4); `Leg1Thigh(Rbone)` → `Leg1Foot[Rft]` (4) |
| `dragon` | 2 | `NPC LLegThigh` → `NPC LLegToe4` (5); `NPC RLegThigh` → `NPC RLegToe2` (5) |
| `dragonpriest` | 2 | `DragPriestNPC L Thigh [LThg]` → `DragPriestNPC L Toe[LToe]` (4); `DragPriestNPC R Thigh [RThg]` → `DragPriestNPC R Toe0 [RToe]` (4) |
| `draugr` | 2 | `NPC L Thigh [LThg]` → `NPC L Toe0 [LToe]` (4); `NPC R Thigh [RThg]` → `NPC R Toe0 [RToe]` (4) |
| `dwarvenspherecenturion` | 0 | - |
| `dwarvenspider` | 0 | - |
| `dwarvensteamcenturion` | 2 | `NPC L Thigh [LThg]` → `NPC L Toe0 [LToe]` (4); `NPC R Thigh [RThg]` → `NPC R Toe0 [RToe]` (4) |
| `falmer` | 2 | `NPC L Thigh` → `NPC L Toe0` (4); `NPC R Thigh` → `NPC R Toe0` (4) |
| `frostbitespider` | 8 | `Leg_L[00]` → `[LToe0]` (6); `Leg_R[00]` → `[RToe0]` (6); `Leg_L[10]` → `[LToe1]` (6); `Leg_R[10]` → `[RToe1]` (6); `Leg_L[20]` → `[LToe2]` (6); `Leg_R[20]` → `[RToe2]` (6); `Leg_L[30]` → `[LToe3]` (6); `Leg_R[30]` → `[RToe3]` (6) |
| `giant` | 2 | `NPC L Thigh [RThg]` → `NPC L Toe0 [RToe]` (4); `NPC R Thigh [RThg]` → `NPC R Toe0 [RToe]` (4) |
| `goat` | 4 | `Goat_LFrontLegShoulderblade` → `Goat_LFrontLegToe` (6); `Goat_RFrontLegShoulderblade` → `Goat_RFrontLegToe` (6); `Goat_LBackLeg_Thigh` → `Goat_LBackLegToe` (4); `Goat_RBackLeg_Thigh` → `Goat_RBackLegToe` (4) |
| `hagraven` | 2 | `NPC L Thigh [LThg]` → `NPC L Toe0 [LToe]` (4); `NPC R Thigh [LThg]` → `NPC R Toe0 [LToe]` (4) |
| `horker` | 4 | `Horker_LFrontLegShoulderblade` → `Horker_LFrontLegToe` (5); `Horker_RFrontLegShoulderblade` → `Horker_RFrontLegToe` (5); `Horker_RBackLeg_Thigh` → `Horker_RBackLegToe` (4); `Horker_LBackLeg_Thigh` → `Horker_LBackLegToe` (4) |
| `horse` | 4 | `HorseFrontRLegScapula` → `HorseFrontRLegFrontHoof` (6); `HorseLScapula` → `HorseLFrontHoof` (6); `HorseLFemur` → `HorseLRearHoof` (5); `HorseRFemur` → `HorseRRearHoof` (5) |
| `icewraith` | 0 | - |
| `mammoth` | 3 | `Mammoth Back R Upperleg` → `Mammoth Back R Foot` (3); `Mammoth Back L Upperleg` → `Mammoth Back L Foot` (3); `Mammoth Spine 1` → `Mammoth Trunk Finger` (15) |
| `mudcrab` | 0 | - |
| `sabrecat` | 10 | `Sabrecat_LeftThigh[LThi]` → `Sabrecat_LeftToe0[LT01]` (5); `Sabrecat_RightThigh[RThi]` → `Sabrecat_RightToe0[RT01]` (5); `Sabrecat_LeftFinger0[LF00]` → `Sabrecat_LeftFinger0[LF01]` (2); `Sabrecat_LeftFinger1[LF10]` → `Sabrecat_LeftFinger1[LF11]` (2); `Sabrecat_LeftFinger2[LF20]` → `Sabrecat_LeftFinger2[LF21]` (2); `Sabrecat_LeftFinger3[RF30]` → `Sabrecat_LeftFinger3[RF31]` (2); `Sabrecat_RightFinger0[RF00]` → `Sabrecat_RightFinger0[RF01]` (2); `Sabrecat_RightFinger1[RF10]` → `Sabrecat_RightFinger1[RF11]` (2); `Sabrecat_RightFinger2[RF20]` → `Sabrecat_RightFinger2[RF21]` (2); `Sabrecat_RightFinger3[RF30]` → `Sabrecat_RightFinger3[RF31]` (2) |
| `skeever` | 8 | `LLeg_Toe1` → `LLeg_Toe1` (1); `RLeg_Toe1` → `RLeg_Toe1` (1); `LLeg_Toe2` → `LLeg_Toe2` (1); `RLeg_Toe2` → `RLeg_Toe2` (1); `RLeg_Toe3` → `RLeg_Toe3` (1); `LLeg_Toe3` → `LLeg_Toe3` (1); `LLeg_Toe4` → `LLeg_Toe4` (1); `RLeg_Toe4` → `RLeg_Toe4` (1) |
| `slaughterfish` | 0 | - |
| `spriggan` | 2 | `NPC L Thigh [LThg]` → `NPC L Toe0 [LToe]` (4); `NPC R Thigh [RThg]` → `NPC R Toe0 [RToe]` (4) |
| `troll` | 2 | `NPC L Thigh [LThg]` → `NPC L Toe0 [LToe]` (4); `NPC R Thigh [RThg]` → `NPC R Toe0 [RToe]` (4) |
| `vampirelord` | 2 | `NPC L Thigh [LThg]` → `NPC L Toe0 [LToe]` (4); `NPC R Thigh [RThg]` → `NPC R Toe0 [RToe]` (4) |
| `werewolfbeast` | 2 | `NPC L Thigh [LThg]` → `NPC L Toe0 [LToe]` (4); `NPC R Thigh [LThg]` → `NPC R Toe0 [LToe]` (4) |
| `wisp` | 0 | - |
| `witchlight` | 0 | - |

### Fallout 4 leg chains

| Skeleton | Legs | Chains |
|---|---|---|
| `alien` | 2 | `LLeg_Thigh` → `LLeg_Toe1` (4); `RLeg_Thigh` → `RLeg_Toe1` (4) |
| `bloatfly` | 0 | - |
| `brahmin` | 2 | `LLeg1` → `LLegToe` (4); `RLeg1` → `RLegToe` (4) |
| `cat` | 4 | `RLeg_Rear_Thigh` → `RLeg_Rear_Toe1` (4); `LLeg_Rear_Thigh` → `LLeg_Rear_Toe1` (4); `RLeg_Front_Collarbone` → `RLeg_Front_Toe1` (5); `LLeg_Front_Collarbone` → `LLeg_Front_Toe1` (5) |
| `character/_1stperson` | 2 | `LLeg_Thigh` → `LLeg_Toe1` (4); `RLeg_Thigh` → `RLeg_Toe1` (4) |
| `createabot` | 2 | `LUpperLegBiped` → `LToeBiped` (8); `RUpperLegBiped` → `RToeBiped` (8) |
| `deathclaw` | 2 | `LThigh` → `LToe4` (5); `RThigh` → `RToe4` (5) |
| `dlc01/handycreateabot` | 0 | - |
| `dlc03/angler` | 12 | `Angler_BN_R_Foot` → `Angler_BN_R_Foot` (1); `Angler_BN_L_Foot` → `Angler_BN_L_Foot` (1); `Angler_BN_R_ToeE_001` → `Angler_BN_R_ToeE_002` (2); `Angler_BN_R_ToeD_001` → `Angler_BN_R_ToeD_002` (2); `Angler_BN_R_ToeC_001` → `Angler_BN_R_ToeC_002` (2); `Angler_BN_R_ToeB_001` → `Angler_BN_R_ToeB_001` (1); `Angler_BN_R_ToeA_001` → `Angler_BN_R_ToeA_001` (1); `Angler_BN_L_ToeA_001` → `Angler_BN_L_ToeA_001` (1); `Angler_BN_L_ToeB_001` → `Angler_BN_L_ToeB_001` (1); `Angler_BN_L_ToeC_001` → `Angler_BN_L_ToeC_002` (2); `Angler_BN_L_ToeD_001` → `Angler_BN_L_ToeD_002` (2); `Angler_BN_L_ToeE_001` → `Angler_BN_L_ToeE_002` (2) |
| `dlc03/fogcrawler` | 0 | - |
| `dlc03/hermit` | 0 | - |
| `dlc03/radchicken` | 8 | `LAnkleToe00` → `LAnkleToe00` (1); `LAnkleToe10` → `LAnkleToe10` (1); `LAnkleToe20` → `LAnkleToe21` (2); `LAnkleToe30` → `LAnkleToe30` (1); `RAnkleToe00` → `RAnkleToe00` (1); `RAnkleToe10` → `RAnkleToe10` (1); `RAnkleToe20` → `RAnkleToe21` (2); `RAnkleToe30` → `RAnkleToe30` (1) |
| `dlc03/radrabbit` | 2 | `RabbitLLegThi` → `RabbitLLegToe` (4); `RabbitRLegThi` → `RabbitRLegToe` (4) |
| `dlc04/bloodworm` | 0 | - |
| `dlc04/cavecricket` | 0 | - |
| `dlc04/swarm` | 0 | - |
| `dogmeat` | 4 | `Dogmeat_Rear_LLeg1` → `Dogmeat_Rear_LLegToe1` (4); `Dogmeat_Rear_RLeg1` → `Dogmeat_Rear_RLegToe1` (4); `Dogmeat_Front_LLegCollarbone` → `Dogmeat_Front_LLegToe1` (5); `Dogmeat_Front_RLegCollarbone` → `Dogmeat_Front_RLegToe1` (5) |
| `eyebot` | 0 | - |
| `feralghoul` | 2 | `LThigh` → `LToe1` (4); `RThigh` → `RToe1` (4) |
| `fevhound` | 4 | `RLeg_Front_Clavicle` → `RLeg_Front_Toe` (5); `LLeg_Front_Clavicle` → `LLeg_Front_Toe` (5); `RLeg_Rear_Thigh` → `RLeg_Rear_Toe` (4); `LLeg_Rear_Thigh` → `LLeg_Rear_Toe` (4) |
| `gorilla` | 2 | `RLeg_Thigh` → `RLeg_Toe1` (4); `LLeg_Thigh` → `LLeg_Toe1` (4) |
| `libertyprime` | 4 | `RLeg_HeelToe` → `RLeg_FootRear` (2); `RLeg_Toe` → `RLeg_FootFront` (2); `LLeg_Toe` → `LLeg_FootFront` (2); `LLeg_HeelToe` → `LLeg_FootRear` (2) |
| `mirelurk` | 0 | - |
| `mirelurkhunter` | 8 | `LLeg11` → `LFoot1` (5); `RLeg11` → `RFoot1` (5); `LLeg21` → `LFoot2` (5); `RLeg21` → `RFoot2` (5); `LLeg31` → `LFoot3` (5); `RLeg31` → `RFoot3` (5); `LLeg41` → `LFoot4` (5); `RLeg41` → `RFoot4` (5) |
| `mirelurkking` | 0 | - |
| `mirelurkqueen` | 0 | - |
| `molerat` | 4 | `Back_LLeg1` → `Back_LLegToe2` (5); `Back_RLeg1` → `Back_RLegToe2` (5); `Front_LLegCollarbone` → `Front_LLegToe2` (6); `Front_RLegCollarbone` → `Front_RLegToe2` (6) |
| `mosquito` | 0 | - |
| `powerarmor` | 2 | `LLeg_Thigh` → `LLeg_Toe1` (4); `RLeg_Thigh` → `RLeg_Toe1` (4) |
| `powerarmor/_1stperson` | 2 | `LLeg_Thigh` → `LLeg_Toe1` (4); `RLeg_Thigh` → `RLeg_Toe1` (4) |
| `radroach` | 0 | - |
| `radscorpion` | 8 | `LLeg11` → `LFoot1` (5); `RLeg11` → `RFoot1` (5); `LLeg21` → `LFoot2` (5); `RLeg21` → `RFoot2` (5); `LLeg31` → `LFoot3` (5); `RLeg31` → `RFoot3` (5); `LLeg41` → `LFoot4` (5); `RLeg41` → `RFoot4` (5) |
| `radstag` | 4 | `LLeg_Rear_Thigh` → `LLeg_Rear_Toe1` (4); `LLeg_Front_Collarbone` → `LLeg_Front_Toe1` (5); `RLeg_Rear_Thigh` → `RLeg_Rear_Toe1` (4); `RLeg_Front_Collarbone` → `RLeg_Front_Toe1` (5) |
| `robot` | 0 | - |
| `stingwing` | 0 | - |
| `supermutant` | 2 | `LLeg_Thigh` → `LLeg_Toe1` (4); `RLeg_Thigh` → `RLeg_Toe1` (4) |
| `supermutantbehemoth` | 2 | `RLeg_Thigh` → `RLeg_Toe1` (4); `LLeg_Thigh` → `LLeg_Toe1` (4) |
| `vertibird` | 0 | - |
| `yaoguai` | 0 | - |

## First-person candidates for a climb

First-person clips whose name says jump, land, climb, mantle, ladder, vault or crouch.

### Oblivion first person (18)

| Directory | Clips |
|---|---|
| `meshes/characters/_1stperson` | `bowjumpland`, `bowjumploop`, `bowjumpstart`, `handtohandjumpland`, `handtohandjumploop`, `handtohandjumpstart`, `jumpland`, `jumploop`, `jumpstart`, `onehandjumpland`, `onehandjumploop`, `onehandjumpstart`, `staffjumpland`, `staffjumploop`, `staffjumpstart`, `twohandjumpland`, `twohandjumploop`, `twohandjumpstart` |

### Fallout 3 first person (37)

| Directory | Clips |
|---|---|
| `meshes/characters/_1stperson` | `1hmjumpland`, `1hmjumplandleft`, `1hmjumplandright`, `1hmjumploop`, `1hmjumploopleft`, `1hmjumploopright`, `1hpjumpland`, `1hpjumploop`, `1hpjumploopleft`, `1hpjumploopright`, `mtjumpland`, `mtjumplandbackward`, `mtjumplandforward`, `mtjumplandleft`, `mtjumplandright`, `mtjumploop`, `mtjumploopbackward`, `mtjumploopforward`, `mtjumploopleft`, `mtjumploopright`, `sneakmtjumpland`, `sneakmtjumplandbackward`, `sneakmtjumplandforward`, `sneakmtjumplandleft`, `sneakmtjumplandright`, `sneakmtjumploopbackward`, `sneakmtjumploopforward`, `sneakmtjumploopleft`, `sneakmtjumploopright` |
| `meshes/characters/_1stperson/locomotion/toddler` | `mtjumplandbackward`, `mtjumplandforward`, `mtjumplandleft`, `mtjumplandright`, `mtjumploopbackward`, `mtjumploopforward`, `mtjumploopleft`, `mtjumploopright` |

### Fallout New Vegas first person (37)

| Directory | Clips |
|---|---|
| `meshes/characters/_1stperson` | `1hmjumpland`, `1hmjumplandleft`, `1hmjumplandright`, `1hmjumploop`, `1hmjumploopleft`, `1hmjumploopright`, `1hpjumpland`, `1hpjumploop`, `1hpjumploopleft`, `1hpjumploopright`, `mtjumpland`, `mtjumplandbackward`, `mtjumplandforward`, `mtjumplandleft`, `mtjumplandright`, `mtjumploop`, `mtjumploopbackward`, `mtjumploopforward`, `mtjumploopleft`, `mtjumploopright`, `sneakmtjumpland`, `sneakmtjumplandbackward`, `sneakmtjumplandforward`, `sneakmtjumplandleft`, `sneakmtjumplandright`, `sneakmtjumploopbackward`, `sneakmtjumploopforward`, `sneakmtjumploopleft`, `sneakmtjumploopright` |
| `meshes/characters/_1stperson/locomotion/toddler` | `mtjumplandbackward`, `mtjumplandforward`, `mtjumplandleft`, `mtjumplandright`, `mtjumploopbackward`, `mtjumploopforward`, `mtjumploopleft`, `mtjumploopright` |

### Skyrim LE first person (11)

| Directory | Clips |
|---|---|
| `meshes/actors/character/_1stperson/animations` | `cannibal_feedcrouching`, `mt_jump`, `mt_jumpfall`, `mt_jumpfallleft`, `mt_jumpfallright`, `mt_jumpfast`, `mt_jumpfastleft`, `mt_jumpfastright`, `mt_jumpland`, `mt_jumplandleft`, `mt_jumplandright` |

### Skyrim SE first person (11)

| Directory | Clips |
|---|---|
| `meshes/actors/character/_1stperson/animations` | `cannibal_feedcrouching`, `mt_jump`, `mt_jumpfall`, `mt_jumpfallleft`, `mt_jumpfallright`, `mt_jumpfast`, `mt_jumpfastleft`, `mt_jumpfastright`, `mt_jumpland`, `mt_jumplandleft`, `mt_jumplandright` |

### Fallout 4 first person (190)

| Directory | Clips |
|---|---|
| `meshes/actors/character/_1stperson/animations/1hm` | `jumpfall`, `jumpimpactland`, `jumpland`, `jumpstart` |
| `meshes/actors/character/_1stperson/animations/2hm` | `jumpfall`, `jumpland`, `jumpstart` |
| `meshes/actors/character/_1stperson/animations/2hmwide` | `jumpfall`, `jumpland`, `jumpstart` |
| `meshes/actors/character/_1stperson/animations/44pistol` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/alienblaster` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/board` | `jumpfall`, `jumpland`, `jumpstart` |
| `meshes/actors/character/_1stperson/animations/boxingglove` | `jumpfall`, `jumpimpactland`, `jumpland`, `jumpstart` |
| `meshes/actors/character/_1stperson/animations/broadsider` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/combatshotgun` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/common` | `jumpimpactland` |
| `meshes/actors/character/_1stperson/animations/covertsidearm` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/cryolator` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/deathclawgauntlet` | `jumpfall`, `jumpland`, `jumpstart` |
| `meshes/actors/character/_1stperson/animations/doublebarrelshotgun` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/fatman` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/flamer` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/flaregun` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/gammagun` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/gatlinglaser` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/gaussrifle` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/h2h` | `jumpfall`, `jumpimpactland`, `jumpland`, `jumpstart` |
| `meshes/actors/character/_1stperson/animations/handmaderevolver` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/handmaderevolvergripstraight` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/huntingrifle` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/junkjet` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/lasermusket` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/laserpistol` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/laserriflegripstraight` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/laserriflerapidgripstraight` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/minigun` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/missilelauncher` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/piperifle` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/piperiflepistol` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/pistol` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/plasmapistol` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/plasmarifle` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/powerfist` | `jumpfall`, `jumpland`, `jumpstart` |
| `meshes/actors/character/_1stperson/animations/railwayrifle` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/rifle` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/submachinegun` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/character/_1stperson/animations/syringer` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/dlc01/character/_1stperson/animations/lightninggun` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/dlc03/character/_1stperson/animations/gammarifle` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/dlc03/character/_1stperson/animations/harpoongun` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/dlc03/character/_1stperson/animations/leveraction` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/dlc04/character/_1stperson/animations/acidsoaker` | `wpnjumpfalladd`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/dlc04/character/_1stperson/animations/handmadeassaultrifle` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/dlc04/character/_1stperson/animations/paddleball` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/dlc04/character/_1stperson/animations/thirstzapper` | `wpnjumpfalladd`, `wpnjumpimpactland`, `wpnjumplandadd`, `wpnjumpstartadd` |
| `meshes/actors/powerarmor/_1stperson/animations/1hm` | `jumpimpactland` |
| `meshes/actors/powerarmor/_1stperson/animations/common` | `jumpimpactland` |
| `meshes/actors/powerarmor/_1stperson/animations/h2h` | `jumpimpactland` |
